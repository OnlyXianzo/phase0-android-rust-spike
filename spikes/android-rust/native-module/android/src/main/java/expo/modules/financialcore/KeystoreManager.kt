package expo.modules.financialcore

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.io.FileOutputStream
import java.security.KeyStore
import java.security.MessageDigest
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private const val ANDROID_KEYSTORE = "AndroidKeyStore"
private const val KEY_ALIAS = "phase0_financial_db_wrap_key"
private const val WRAPPED_KEY_FILENAME = "phase0_wrapped_db_key.bin"
private const val AES_GCM_TRANSFORMATION = "AES/GCM/NoPadding"
private const val GCM_TAG_BITS = 128
private const val DB_KEY_BYTES = 32

data class KeystoreOpenMeta(
  val keyCreated: Boolean,
  val keyAlias: String,
  val keyFingerprint: String,
  val wrappedFilePath: String
)

class KeystoreManager(private val context: Context) {
  private val lock = Any()

  private fun wrappedKeyFile(): File {
    return File(context.noBackupFilesDir, WRAPPED_KEY_FILENAME)
  }

  private fun sha256Prefix(bytes: ByteArray): String {
    val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
    return digest.take(6).joinToString("") { "%02x".format(it) }
  }

  private fun toHex(bytes: ByteArray): String {
    val sb = StringBuilder(bytes.size * 2)
    for (b in bytes) {
      sb.append("%02x".format(b))
    }
    return sb.toString()
  }

  private fun ensureWrappingSecretKey(
    logStep: (String) -> Unit
  ): Pair<SecretKey, Boolean> {
    val ks = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
    if (ks.containsAlias(KEY_ALIAS)) {
      val existing = ks.getKey(KEY_ALIAS, null) as? SecretKey
      if (existing != null) {
        logStep("keystore alias=$KEY_ALIAS loaded existing SecretKey")
        return existing to false
      }
    }

    val keyGen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
    val spec = KeyGenParameterSpec.Builder(
      KEY_ALIAS,
      KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
    )
      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
      .setKeySize(256)
      .setRandomizedEncryptionRequired(true)
      .build()

    keyGen.init(spec)
    val generated = keyGen.generateKey()
    logStep("keystore alias=$KEY_ALIAS generated AES-256-GCM non-exportable key")
    return generated to true
  }

  /**
   * Unwraps (or generates and wraps on first run) the 32-byte SQLCipher DB key using
   * Android Keystore AES-256-GCM, passes the hex key to [block], and zeroes sensitive arrays.
   */
  fun <T> withDbKeyHex(
    logStep: (String) -> Unit,
    block: (keyHex: String, meta: KeystoreOpenMeta) -> T
  ): T = synchronized(lock) {
    val file = wrappedKeyFile()
    val (secretKey, aliasCreated) = ensureWrappingSecretKey(logStep)
    val rawKey: ByteArray
    val createdNewDbKey: Boolean

    if (file.exists() && !aliasCreated) {
      val blob = file.readBytes()
      if (blob.size < 16) {
        throw IllegalStateException("Corrupt wrapped key file size=${blob.size}")
      }
      val ivLen = blob[0].toInt() and 0xFF
      if (ivLen <= 0 || blob.size <= 1 + ivLen) {
        throw IllegalStateException("Invalid wrapped key IV length=$ivLen")
      }
      val iv = blob.copyOfRange(1, 1 + ivLen)
      val ciphertext = blob.copyOfRange(1 + ivLen, blob.size)

      val cipher = Cipher.getInstance(AES_GCM_TRANSFORMATION)
      cipher.init(Cipher.DECRYPT_MODE, secretKey, GCMParameterSpec(GCM_TAG_BITS, iv))
      rawKey = cipher.doFinal(ciphertext)
      if (rawKey.size != DB_KEY_BYTES) {
        rawKey.fill(0)
        throw IllegalStateException("Unwrapped DB key length=${rawKey.size} != $DB_KEY_BYTES")
      }
      createdNewDbKey = false
      logStep("unwrapped DB key from ${file.absolutePath} ivLen=$ivLen")
    } else {
      rawKey = ByteArray(DB_KEY_BYTES)
      SecureRandom().nextBytes(rawKey)
      val cipher = Cipher.getInstance(AES_GCM_TRANSFORMATION)
      cipher.init(Cipher.ENCRYPT_MODE, secretKey)
      val iv = cipher.iv
      val ciphertext = cipher.doFinal(rawKey)

      val tmpFile = File(file.parentFile, "${file.name}.tmp")
      FileOutputStream(tmpFile).use { fos ->
        fos.write(byteArrayOf(iv.size.toByte()))
        fos.write(iv)
        fos.write(ciphertext)
        fos.fd.sync()
      }
      if (!tmpFile.renameTo(file)) {
        file.writeBytes(byteArrayOf(iv.size.toByte()) + iv + ciphertext)
        tmpFile.delete()
      }
      createdNewDbKey = true
      logStep(
        "generated 32-byte DB key, wrapped with AES-256-GCM ivLen=${iv.size}, saved to ${file.absolutePath}"
      )
    }

    val keyHex = toHex(rawKey)
    val keyFp = sha256Prefix(keyHex.toByteArray(Charsets.UTF_8))
    return@synchronized try {
      logStep("passing redacted DB key to Rust key_len=${keyHex.length} key_fp=$keyFp")
      block(
        keyHex,
        KeystoreOpenMeta(
          keyCreated = createdNewDbKey,
          keyAlias = KEY_ALIAS,
          keyFingerprint = keyFp,
          wrappedFilePath = file.absolutePath
        )
      )
    } finally {
      rawKey.fill(0)
    }
  }

  fun deleteStoredKey(logStep: (String) -> Unit): Map<String, Any> = synchronized(lock) {
    val file = wrappedKeyFile()
    val fileDeleted = if (file.exists()) file.delete() else false
    var aliasDeleted = false
    val ks = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
    if (ks.containsAlias(KEY_ALIAS)) {
      ks.deleteEntry(KEY_ALIAS)
      aliasDeleted = true
    }
    logStep("deleted wrappedFile=$fileDeleted path=${file.absolutePath} keystoreAlias=$aliasDeleted")
    mapOf(
      "fileDeleted" to fileDeleted,
      "aliasDeleted" to aliasDeleted,
      "wrappedFilePath" to file.absolutePath
    )
  }

  fun hasStoredKey(): Boolean = synchronized(lock) {
    val ks = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
    wrappedKeyFile().exists() && ks.containsAlias(KEY_ALIAS)
  }
}
