package expo.modules.financialcore

import android.content.Intent
import android.os.Build
import android.util.Log
import com.sun.jna.Native
import expo.modules.kotlin.exception.CodedException
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import uniffi.financial_core.FinancialException
import uniffi.financial_core.LogSink
import uniffi.financial_core.closeDb as rustCloseDb
import uniffi.financial_core.getCoreVersion as rustGetCoreVersion
import uniffi.financial_core.initLogging as rustInitLogging
import uniffi.financial_core.openDb as rustOpenDb
import uniffi.financial_core.ping as rustPing
import uniffi.financial_core.setCorrelationId as rustSetCorrelationId
import uniffi.financial_core.verifyDbFileEncrypted as rustVerifyDbEncrypted
import java.io.File
import java.io.FileOutputStream
import java.security.MessageDigest
import java.util.concurrent.Executors

private const val LOG_TAG = "FinCore"
private const val LOG_MAX_BYTES = 5L * 1024L * 1024L
private const val MAX_RECENT_LOGS = 600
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

  private fun dbFile(): File {
    val ctx = appContext.reactContext
      ?: throw CodedException("ERR_NO_CONTEXT", "ReactContext unavailable", null)
    return File(ctx.noBackupFilesDir, DB_FILENAME)
  }

  private fun sha256Prefix(input: String): String {
    val digest = MessageDigest.getInstance("SHA-256").digest(input.toByteArray(Charsets.UTF_8))
    return digest.take(6).joinToString("") { "%02x".format(it) }
  }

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
          // Ignore if JS catalyst instance is not yet attached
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

  private fun parseAutoRunTests(intent: Intent?): Boolean {
    val extras = intent?.extras ?: return false
    if (!extras.containsKey("AUTO_RUN_TESTS")) return false
    val raw = @Suppress("DEPRECATION") extras.get("AUTO_RUN_TESTS")
    return when (raw) {
      is Boolean -> raw
      is String -> raw.equals("true", ignoreCase = true) || raw == "1"
      is Int -> raw != 0
      else -> false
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
      val autoRun = parseAutoRunTests(intent)
      logKt("INFO", "sys", "OnNewIntent", "STEP", "action=${intent.action} autoRunTests=$autoRun")
    }

    AsyncFunction("ping") { message: String, corrId: String ->
      val startNs = System.nanoTime()
      val thread = Thread.currentThread().name
      logKt("DEBUG", corrId, "ping", "ENTER", "msgLen=${message.length} thread=$thread")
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
      } catch (t: Throwable) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "ping", "ERROR", "throwable=${t::class.java.simpleName}:${t.message} duration_us=$durUs")
        throw CodedException("ERR_NATIVE", t.message ?: "Native error", t)
      }
    }

    AsyncFunction("getCoreVersion") { corrId: String ->
      val startNs = System.nanoTime()
      val thread = Thread.currentThread().name
      logKt("DEBUG", corrId, "getCoreVersion", "ENTER", "thread=$thread")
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

    AsyncFunction("openDbWithHex") { keyHex: String, corrId: String ->
      val startNs = System.nanoTime()
      val path = dbFile().absolutePath
      val thread = Thread.currentThread().name
      logKt(
        "DEBUG",
        corrId,
        "openDbWithHex",
        "ENTER",
        "path=$path key_len=${keyHex.length} key_fp=${sha256Prefix(keyHex)} thread=$thread"
      )
      try {
        withCorrId(corrId) { rustOpenDb(path, keyHex) }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("DEBUG", corrId, "openDbWithHex", "EXIT", "path=$path duration_us=$durUs")
        return@AsyncFunction path
      } catch (e: FinancialException) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "openDbWithHex", "ERROR", "rustError=${e.message} duration_us=$durUs")
        throw CodedException("ERR_RUST", e.message ?: "open_db failed", e)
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

    AsyncFunction("verifyDbEncrypted") { corrId: String ->
      val startNs = System.nanoTime()
      val path = dbFile().absolutePath
      logKt("DEBUG", corrId, "verifyDbEncrypted", "ENTER", "path=$path")
      try {
        val check = withCorrId(corrId) { rustVerifyDbEncrypted(path) }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt(
          "DEBUG",
          corrId,
          "verifyDbEncrypted",
          "EXIT",
          "isEncrypted=${check.isEncrypted} magic=${check.magicHexPrefix} cipher=${check.cipherVersion} duration_us=$durUs"
        )
        return@AsyncFunction mapOf(
          "isEncrypted" to check.isEncrypted,
          "magicHexPrefix" to check.magicHexPrefix,
          "cipherVersion" to check.cipherVersion,
          "openDurationUs" to check.openDurationUs.toLong(),
          "dbPath" to path
        )
      } catch (e: FinancialException) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "verifyDbEncrypted", "ERROR", "rustError=${e.message} duration_us=$durUs")
        throw CodedException("ERR_RUST", e.message ?: "verify_db_file_encrypted failed", e)
      }
    }

    AsyncFunction("testWrongAndMissingKey") { validKeyHex: String, corrId: String ->
      val startNs = System.nanoTime()
      val path = dbFile().absolutePath
      logKt("DEBUG", corrId, "testWrongAndMissingKey", "ENTER", "path=$path")
      try {
        withCorrId(corrId) { rustCloseDb() }
        var wrongRejected = false
        var wrongMsg = ""
        try {
          val wrongKey = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
          withCorrId(corrId) { rustOpenDb(path, wrongKey) }
        } catch (e: FinancialException.WrongKeyOrNotADatabase) {
          wrongRejected = true
          wrongMsg = e.message ?: "WrongKeyOrNotADatabase"
        }
        var emptyRejected = false
        var emptyMsg = ""
        try {
          withCorrId(corrId) { rustOpenDb(path, "") }
        } catch (e: FinancialException.InvalidInput) {
          emptyRejected = true
          emptyMsg = e.message ?: "InvalidInput"
        }
        // Re-open with valid key before returning
        withCorrId(corrId) { rustOpenDb(path, validKeyHex) }
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt(
          "DEBUG",
          corrId,
          "testWrongAndMissingKey",
          "EXIT",
          "wrongRejected=$wrongRejected emptyRejected=$emptyRejected duration_us=$durUs"
        )
        return@AsyncFunction mapOf(
          "wrongRejected" to wrongRejected,
          "wrongMsg" to wrongMsg,
          "emptyRejected" to emptyRejected,
          "emptyMsg" to emptyMsg
        )
      } catch (t: Throwable) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "testWrongAndMissingKey", "ERROR", "err=${t.message} duration_us=$durUs")
        throw CodedException("ERR_NATIVE", t.message ?: "Key rejection test failed", t)
      }
    }

    AsyncFunction("getLaunchConfig") {
      val intent = latestIntent ?: appContext.currentActivity?.intent
      val autoRun = parseAutoRunTests(intent)
      val ctx = appContext.reactContext
      val logPath = ctx?.let { File(it.filesDir, "logs/phase0.log").absolutePath } ?: ""
      logKt("INFO", "sys", "getLaunchConfig", "EXIT", "autoRunTests=$autoRun logPath=$logPath")
      return@AsyncFunction mapOf(
        "autoRunTests" to autoRun,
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

    AsyncFunction("emitMachineResult") { jsonPayload: String ->
      val line = "PHASE0_RESULT $jsonPayload"
      Log.i(LOG_TAG, line)
      synchronized(logLock) {
        writeLogFileLocked(line)
      }
      return@AsyncFunction true
    }
  }
}
