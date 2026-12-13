package expo.modules.financialcore

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Debug
import android.util.Log
import com.sun.jna.Native
import expo.modules.kotlin.exception.CodedException
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import uniffi.financial_core.FinancialException
import uniffi.financial_core.LogSink
import uniffi.financial_core.Transaction
import uniffi.financial_core.addTransaction as rustAddTransaction
import uniffi.financial_core.closeDb as rustCloseDb
import uniffi.financial_core.deleteTransaction as rustDeleteTransaction
import uniffi.financial_core.getBalance as rustGetBalance
import uniffi.financial_core.getCoreVersion as rustGetCoreVersion
import uniffi.financial_core.initLogging as rustInitLogging
import uniffi.financial_core.listTransactions as rustListTransactions
import uniffi.financial_core.openDb as rustOpenDb
import uniffi.financial_core.ping as rustPing
import uniffi.financial_core.resetAll as rustResetAll
import uniffi.financial_core.setCorrelationId as rustSetCorrelationId
import uniffi.financial_core.updateTransaction as rustUpdateTransaction
import uniffi.financial_core.verifyDbFileEncrypted as rustVerifyDbEncrypted
import java.io.File
import java.io.FileOutputStream
import java.util.concurrent.Executors

private const val LOG_TAG = "FinCore"
private const val LOG_MAX_BYTES = 5L * 1024L * 1024L
private const val MAX_RECENT_LOGS = 800
private const val MAX_CLIPBOARD_BYTES = 400 * 1024
private const val DB_FILENAME = "phase0_financial.db"

class FinancialCoreModule : Module() {
  @Volatile
  private var latestIntent: Intent? = null

  @Volatile
  private var loggingInitialized = false

  private val logLock = Any()
  private val recentLogs = ArrayDeque<String>(MAX_RECENT_LOGS)
  private val eventExecutor = Executors.newSingleThreadExecutor { runnable ->
    Thread(runnable, "FinCoreLogEmitter").apply { isDaemon = true }
  }

  private val rustSink = object : LogSink {
    override fun onLog(line: String) {
      recordAndEmit(line)
    }
  }

  private fun requireContext(): Context {
    return appContext.reactContext
      ?: throw CodedException("ERR_NO_CONTEXT", "ReactContext unavailable", null)
  }

  private fun dbFile(): File = File(requireContext().noBackupFilesDir, DB_FILENAME)

  private fun keystoreManager(): KeystoreManager = KeystoreManager(requireContext())

  private fun formatLog(
    level: String,
    layer: String,
    corrId: String,
    target: String,
    event: String,
    details: String
  ): String {
    val ts = System.currentTimeMillis()
    return "[$ts] [$level] [LAYER:$layer] [corr=$corrId] $target $event {$details}"
  }

  private fun recordAndEmit(line: String) {
    when {
      line.contains("[ERROR]") -> Log.e(LOG_TAG, line)
      line.contains("[WARN]") -> Log.w(LOG_TAG, line)
      line.contains("[INFO]") -> Log.i(LOG_TAG, line)
      else -> Log.d(LOG_TAG, line)
    }
    synchronized(logLock) {
      if (recentLogs.size >= MAX_RECENT_LOGS) {
        recentLogs.removeFirst()
      }
      recentLogs.addLast(line)
      writeLogFileLocked(line)
    }
    if (!eventExecutor.isShutdown) {
      eventExecutor.execute {
        try {
          sendEvent("onLog", mapOf("line" to line))
        } catch (_: Throwable) {
          // Ignore if JS listener is not attached yet
        }
      }
    }
  }

  private fun writeLogFileLocked(line: String) {
    val ctx = appContext.reactContext ?: return
    try {
      val logDir = File(ctx.filesDir, "logs")
      if (!logDir.exists()) {
        logDir.mkdirs()
      }
      val logFile = File(logDir, "phase0.log")
      if (logFile.exists() && logFile.length() >= LOG_MAX_BYTES) {
        val rotated = File(logDir, "phase0.log.1")
        if (rotated.exists()) {
          rotated.delete()
        }
        logFile.renameTo(rotated)
      }
      FileOutputStream(logFile, true).use { fos ->
        fos.write((line + "\n").toByteArray(Charsets.UTF_8))
      }
    } catch (t: Throwable) {
      Log.e(LOG_TAG, "Failed writing phase0.log: ${t.message}")
    }
  }

  private fun logKt(
    level: String,
    corrId: String,
    fnName: String,
    event: String,
    details: String
  ) {
    val line = formatLog(
      level = level,
      layer = "KT",
      corrId = corrId,
      target = "FinancialCoreModule::$fnName",
      event = event,
      details = details
    )
    recordAndEmit(line)
  }

  private fun ensureRustLogging() {
    if (loggingInitialized) return
    synchronized(this) {
      if (loggingInitialized) return
      System.loadLibrary("jnidispatch")
      rustInitLogging(rustSink)
      loggingInitialized = true
    }
  }

  private inline fun <T> withCorrId(corrId: String, block: () -> T): T {
    ensureRustLogging()
    rustSetCorrelationId(corrId)
    return try {
      block()
    } finally {
      rustSetCorrelationId("")
    }
  }

  private fun parsePaise(paiseStr: String): Long {
    return paiseStr.trim().toLongOrNull()
      ?: throw CodedException("ERR_INVALID_INPUT", "Invalid integer paise string: $paiseStr", null)
  }

  private fun txnToMap(tx: Transaction): Map<String, Any> = mapOf(
    "id" to tx.id,
    "amountPaise" to tx.amountPaise.toString(),
    "description" to tx.description,
    "idempotencyKey" to tx.idempotencyKey,
    "createdAtMs" to tx.createdAtMs,
    "updatedAtMs" to tx.updatedAtMs
  )

  private fun parseExtraBool(intent: Intent?, key: String): Boolean {
    val extras = intent?.extras ?: return false
    if (!extras.containsKey(key)) return false
    val raw = @Suppress("DEPRECATION") extras.get(key)
    return when (raw) {
      is Boolean -> raw
      is String -> raw.equals("true", ignoreCase = true) || raw == "1"
      is Int -> raw != 0
      else -> false
    }
  }

  private fun openDbViaKeystoreInternal(corrId: String, fnName: String): Map<String, Any> {
    val path = dbFile().absolutePath
    val km = keystoreManager()
    return km.withDbKeyHex(
      logStep = { msg -> logKt("DEBUG", corrId, fnName, "STEP", msg) }
    ) { keyHex, meta ->
      withCorrId(corrId) {
        rustOpenDb(path, keyHex)
        val header = rustVerifyDbEncrypted(path)
        val balance = rustGetBalance()
        mapOf(
          "dbPath" to path,
          "keyCreated" to meta.keyCreated,
          "keyAlias" to meta.keyAlias,
          "keyFingerprint" to meta.keyFingerprint,
          "wrappedFilePath" to meta.wrappedFilePath,
          "isEncrypted" to header.isEncrypted,
          "magicHexPrefix" to header.magicHexPrefix,
          "cipherVersion" to header.cipherVersion,
          "balancePaise" to balance.toString()
        )
      }
    }
  }

  override fun definition() = ModuleDefinition {
    Name("FinancialCore")

    Events("onLog")

    OnCreate {
      try {
        ensureRustLogging()
        logKt("INFO", "sys", "OnCreate", "STEP", "rust LogSink attached")
      } catch (t: Throwable) {
        Log.e(LOG_TAG, "Failed init in OnCreate: ${t.message}", t)
      }
    }

    OnDestroy {
      eventExecutor.shutdownNow()
    }

    OnNewIntent { intent ->
      latestIntent = intent
      val autoRun = parseExtraBool(intent, "AUTO_RUN_TESTS")
      val verifyPersist = parseExtraBool(intent, "VERIFY_PERSISTENCE")
      logKt(
        "INFO",
        "sys",
        "OnNewIntent",
        "STEP",
        "action=${intent.action} autoRunTests=$autoRun verifyPersistence=$verifyPersist"
      )
    }

    AsyncFunction("ping") { message: String, corrId: String ->
      val startNs = System.nanoTime()
      logKt("DEBUG", corrId, "ping", "ENTER", "msgLen=${message.length} thread=${Thread.currentThread().name}")
      try {
        val reply = withCorrId(corrId) { rustPing(message) }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt(
          "DEBUG",
          corrId,
          "ping",
          "EXIT",
          "reply=$reply jnaVersion=${Native.VERSION} ptrSize=${Native.POINTER_SIZE} duration_us=$durUs"
        )
        return@AsyncFunction mapOf(
          "reply" to reply,
          "jnaVersion" to Native.VERSION,
          "pointerSize" to Native.POINTER_SIZE,
          "abiList" to Build.SUPPORTED_ABIS.joinToString(",")
        )
      } catch (e: FinancialException) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "ping", "ERROR", "rustError=${e.message} duration_us=$durUs")
        throw CodedException("ERR_RUST", e.message ?: "Rust error", e)
      }
    }

    AsyncFunction("getCoreVersion") { corrId: String ->
      val startNs = System.nanoTime()
      logKt("DEBUG", corrId, "getCoreVersion", "ENTER", "thread=${Thread.currentThread().name}")
      try {
        val version = withCorrId(corrId) { rustGetCoreVersion() }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("DEBUG", corrId, "getCoreVersion", "EXIT", "version=$version duration_us=$durUs")
        return@AsyncFunction version
      } catch (t: Throwable) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "getCoreVersion", "ERROR", "error=${t.message} duration_us=$durUs")
        throw CodedException("ERR_RUST", t.message ?: "Failed to read version", t)
      }
    }

    AsyncFunction("initDbWithKeystore") { corrId: String ->
      val startNs = System.nanoTime()
      logKt(
        "DEBUG",
        corrId,
        "initDbWithKeystore",
        "ENTER",
        "path=${dbFile().absolutePath} thread=${Thread.currentThread().name}"
      )
      try {
        val res = openDbViaKeystoreInternal(corrId, "initDbWithKeystore")
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt(
          "DEBUG",
          corrId,
          "initDbWithKeystore",
          "EXIT",
          "keyCreated=${res["keyCreated"]} keyFp=${res["keyFingerprint"]} encrypted=${res["isEncrypted"]} duration_us=$durUs"
        )
        return@AsyncFunction res
      } catch (t: Throwable) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "initDbWithKeystore", "ERROR", "error=${t.message} duration_us=$durUs")
        throw CodedException("ERR_KEYSTORE_OR_DB", t.message ?: "initDbWithKeystore failed", t)
      }
    }

    AsyncFunction("closeDb") { corrId: String ->
      val startNs = System.nanoTime()
      logKt("DEBUG", corrId, "closeDb", "ENTER", "thread=${Thread.currentThread().name}")
      try {
        withCorrId(corrId) { rustCloseDb() }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("DEBUG", corrId, "closeDb", "EXIT", "duration_us=$durUs")
        return@AsyncFunction true
      } catch (e: FinancialException) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "closeDb", "ERROR", "rustError=${e.message} duration_us=$durUs")
        throw CodedException("ERR_RUST", e.message ?: "close_db failed", e)
      }
    }

    AsyncFunction("addTransaction") { amountPaiseStr: String, description: String, idempotencyKey: String, corrId: String ->
      val startNs = System.nanoTime()
      val amountPaise = parsePaise(amountPaiseStr)
      logKt(
        "DEBUG",
        corrId,
        "addTransaction",
        "ENTER",
        "amountPaise=$amountPaise descLen=${description.length} idemp=$idempotencyKey thread=${Thread.currentThread().name}"
      )
      try {
        val tx = withCorrId(corrId) { rustAddTransaction(amountPaise, description, idempotencyKey) }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("DEBUG", corrId, "addTransaction", "EXIT", "txId=${tx.id} duration_us=$durUs")
        return@AsyncFunction txnToMap(tx)
      } catch (e: FinancialException) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "addTransaction", "ERROR", "rustError=${e.message} duration_us=$durUs")
        throw CodedException("ERR_RUST", e.message ?: "addTransaction failed", e)
      }
    }

    AsyncFunction("updateTransaction") { id: String, amountPaiseStr: String, description: String, corrId: String ->
      val startNs = System.nanoTime()
      val amountPaise = parsePaise(amountPaiseStr)
      logKt(
        "DEBUG",
        corrId,
        "updateTransaction",
        "ENTER",
        "id=$id amountPaise=$amountPaise descLen=${description.length} thread=${Thread.currentThread().name}"
      )
      try {
        val tx = withCorrId(corrId) { rustUpdateTransaction(id, amountPaise, description) }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("DEBUG", corrId, "updateTransaction", "EXIT", "txId=${tx.id} duration_us=$durUs")
        return@AsyncFunction txnToMap(tx)
      } catch (e: FinancialException) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "updateTransaction", "ERROR", "rustError=${e.message} duration_us=$durUs")
        throw CodedException("ERR_RUST", e.message ?: "updateTransaction failed", e)
      }
    }

    AsyncFunction("deleteTransaction") { id: String, corrId: String ->
      val startNs = System.nanoTime()
      logKt("DEBUG", corrId, "deleteTransaction", "ENTER", "id=$id thread=${Thread.currentThread().name}")
      try {
        withCorrId(corrId) { rustDeleteTransaction(id) }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("DEBUG", corrId, "deleteTransaction", "EXIT", "id=$id duration_us=$durUs")
        return@AsyncFunction true
      } catch (e: FinancialException) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "deleteTransaction", "ERROR", "rustError=${e.message} duration_us=$durUs")
        throw CodedException("ERR_RUST", e.message ?: "deleteTransaction failed", e)
      }
    }

    AsyncFunction("listTransactions") { corrId: String ->
      val startNs = System.nanoTime()
      logKt("DEBUG", corrId, "listTransactions", "ENTER", "thread=${Thread.currentThread().name}")
      try {
        val list = withCorrId(corrId) { rustListTransactions() }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("DEBUG", corrId, "listTransactions", "EXIT", "count=${list.size} duration_us=$durUs")
        return@AsyncFunction list.map { txnToMap(it) }
      } catch (e: FinancialException) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "listTransactions", "ERROR", "rustError=${e.message} duration_us=$durUs")
        throw CodedException("ERR_RUST", e.message ?: "listTransactions failed", e)
      }
    }

    AsyncFunction("getBalance") { corrId: String ->
      val startNs = System.nanoTime()
      logKt("DEBUG", corrId, "getBalance", "ENTER", "thread=${Thread.currentThread().name}")
      try {
        val bal = withCorrId(corrId) { rustGetBalance() }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("DEBUG", corrId, "getBalance", "EXIT", "balancePaise=$bal duration_us=$durUs")
        return@AsyncFunction bal.toString()
      } catch (e: FinancialException) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "getBalance", "ERROR", "rustError=${e.message} duration_us=$durUs")
        throw CodedException("ERR_RUST", e.message ?: "getBalance failed", e)
      }
    }

    AsyncFunction("resetAll") { corrId: String ->
      val startNs = System.nanoTime()
      logKt("DEBUG", corrId, "resetAll", "ENTER", "thread=${Thread.currentThread().name}")
      try {
        val bal = withCorrId(corrId) {
          rustResetAll()
          rustGetBalance()
        }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("DEBUG", corrId, "resetAll", "EXIT", "balancePaise=$bal duration_us=$durUs")
        return@AsyncFunction bal.toString()
      } catch (e: FinancialException) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "resetAll", "ERROR", "rustError=${e.message} duration_us=$durUs")
        throw CodedException("ERR_RUST", e.message ?: "resetAll failed", e)
      }
    }

    AsyncFunction("openWithWrongKey") { corrId: String ->
      val startNs = System.nanoTime()
      val path = dbFile().absolutePath
      logKt("DEBUG", corrId, "openWithWrongKey", "ENTER", "path=$path")
      var rejected = false
      var errorType = ""
      var errorMessage = ""
      try {
        if (!dbFile().exists()) {
          openDbViaKeystoreInternal(corrId, "openWithWrongKey")
        }
        withCorrId(corrId) { rustCloseDb() }
        try {
          val wrongKey = "ff".repeat(32)
          withCorrId(corrId) { rustOpenDb(path, wrongKey) }
        } catch (e: FinancialException.WrongKeyOrNotADatabase) {
          rejected = true
          errorType = "WrongKeyOrNotADatabase"
          errorMessage = e.message ?: ""
        } finally {
          openDbViaKeystoreInternal(corrId, "openWithWrongKey_restore")
        }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("DEBUG", corrId, "openWithWrongKey", "EXIT", "rejected=$rejected errorType=$errorType duration_us=$durUs")
        return@AsyncFunction mapOf(
          "rejected" to rejected,
          "errorType" to errorType,
          "errorMessage" to errorMessage
        )
      } catch (t: Throwable) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "openWithWrongKey", "ERROR", "err=${t.message} duration_us=$durUs")
        throw CodedException("ERR_TEST", t.message ?: "openWithWrongKey failed", t)
      }
    }

    AsyncFunction("openWithoutKey") { corrId: String ->
      val startNs = System.nanoTime()
      val path = dbFile().absolutePath
      logKt("DEBUG", corrId, "openWithoutKey", "ENTER", "path=$path")
      var rejected = false
      var errorType = ""
      var errorMessage = ""
      try {
        if (!dbFile().exists()) {
          openDbViaKeystoreInternal(corrId, "openWithoutKey")
        }
        withCorrId(corrId) { rustCloseDb() }
        try {
          withCorrId(corrId) { rustOpenDb(path, "") }
        } catch (e: FinancialException.InvalidInput) {
          rejected = true
          errorType = "InvalidInput"
          errorMessage = e.message ?: ""
        } finally {
          openDbViaKeystoreInternal(corrId, "openWithoutKey_restore")
        }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("DEBUG", corrId, "openWithoutKey", "EXIT", "rejected=$rejected errorType=$errorType duration_us=$durUs")
        return@AsyncFunction mapOf(
          "rejected" to rejected,
          "errorType" to errorType,
          "errorMessage" to errorMessage
        )
      } catch (t: Throwable) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "openWithoutKey", "ERROR", "err=${t.message} duration_us=$durUs")
        throw CodedException("ERR_TEST", t.message ?: "openWithoutKey failed", t)
      }
    }

    AsyncFunction("deleteStoredKeyForTest") { corrId: String ->
      val startNs = System.nanoTime()
      logKt("DEBUG", corrId, "deleteStoredKeyForTest", "ENTER", "thread=${Thread.currentThread().name}")
      try {
        val res = keystoreManager().deleteStoredKey { msg ->
          logKt("DEBUG", corrId, "deleteStoredKeyForTest", "STEP", msg)
        }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("DEBUG", corrId, "deleteStoredKeyForTest", "EXIT", "duration_us=$durUs")
        return@AsyncFunction res
      } catch (t: Throwable) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "deleteStoredKeyForTest", "ERROR", "err=${t.message} duration_us=$durUs")
        throw CodedException("ERR_TEST", t.message ?: "deleteStoredKeyForTest failed", t)
      }
    }

    AsyncFunction("hasStoredKey") {
      return@AsyncFunction keystoreManager().hasStoredKey()
    }

    AsyncFunction("getProcessPssKb") {
      val info = Debug.MemoryInfo()
      Debug.getMemoryInfo(info)
      return@AsyncFunction info.totalPss
    }

    AsyncFunction("copyToClipboard") { text: String, corrId: String ->
      logKt("DEBUG", corrId, "copyToClipboard", "ENTER", "bytes=${text.length}")
      val ctx = requireContext()
      val cm = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
      val safeText = if (text.length > MAX_CLIPBOARD_BYTES) {
        text.substring(text.length - MAX_CLIPBOARD_BYTES)
      } else {
        text
      }
      cm.setPrimaryClip(ClipData.newPlainText("Phase0 Logs", safeText))
      logKt("DEBUG", corrId, "copyToClipboard", "EXIT", "copiedBytes=${safeText.length}")
      return@AsyncFunction safeText.length
    }

    AsyncFunction("getLaunchConfig") {
      val intent = latestIntent ?: appContext.currentActivity?.intent
      val autoRun = parseExtraBool(intent, "AUTO_RUN_TESTS")
      val verifyPersist = parseExtraBool(intent, "VERIFY_PERSISTENCE")
      val ctx = appContext.reactContext
      val logPath = ctx?.let { File(it.filesDir, "logs/phase0.log").absolutePath } ?: ""
      logKt(
        "INFO",
        "sys",
        "getLaunchConfig",
        "EXIT",
        "autoRunTests=$autoRun verifyPersistence=$verifyPersist logPath=$logPath"
      )
      return@AsyncFunction mapOf(
        "autoRunTests" to autoRun,
        "verifyPersistence" to verifyPersist,
        "logPath" to logPath
      )
    }

    AsyncFunction("getRecentLogs") {
      synchronized(logLock) {
        return@AsyncFunction recentLogs.toList()
      }
    }

    AsyncFunction("clearLogs") {
      synchronized(logLock) {
        recentLogs.clear()
      }
      return@AsyncFunction true
    }

    AsyncFunction("appendClientLog") { formattedLine: String ->
      recordAndEmit(formattedLine)
      return@AsyncFunction true
    }

    AsyncFunction("emitMachineResult") { tagPrefix: String, jsonPayload: String ->
      val line = "$tagPrefix $jsonPayload"
      Log.i(LOG_TAG, line)
      synchronized(logLock) {
        writeLogFileLocked(line)
      }
      return@AsyncFunction true
    }
  }
}
