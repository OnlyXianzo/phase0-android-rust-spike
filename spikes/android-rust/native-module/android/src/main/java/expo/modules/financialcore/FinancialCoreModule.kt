package expo.modules.financialcore

import android.content.Context
import android.content.Intent
import android.os.Build
import android.util.Log
import com.sun.jna.Native
import expo.modules.kotlin.exception.CodedException
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import uniffi.financial_core.FinancialException
import uniffi.financial_core.getCoreVersion as rustGetCoreVersion
import uniffi.financial_core.ping as rustPing
import java.io.File
import java.io.FileOutputStream

private const val LOG_TAG = "FinCore"
private const val LOG_MAX_BYTES = 5L * 1024L * 1024L

class FinancialCoreModule : Module() {
  @Volatile
  private var latestIntent: Intent? = null
  private val logLock = Any()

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

  private fun writeLogFile(line: String) {
    val ctx = appContext.reactContext ?: return
    synchronized(logLock) {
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
    when (level) {
      "ERROR" -> Log.e(LOG_TAG, line)
      "WARN" -> Log.w(LOG_TAG, line)
      "INFO" -> Log.i(LOG_TAG, line)
      else -> Log.d(LOG_TAG, line)
    }
    writeLogFile(line)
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
        System.loadLibrary("jnidispatch")
        val jnaVersion = Native.VERSION
        val ptrSize = Native.POINTER_SIZE
        val reply = rustPing(message)
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt(
          "DEBUG",
          corrId,
          "ping",
          "EXIT",
          "reply=$reply jnaVersion=$jnaVersion ptrSize=$ptrSize duration_us=$durUs"
        )
        return@AsyncFunction mapOf(
          "reply" to reply,
          "jnaVersion" to jnaVersion,
          "pointerSize" to ptrSize,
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
        val version = rustGetCoreVersion()
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("DEBUG", corrId, "getCoreVersion", "EXIT", "version=$version duration_us=$durUs")
        return@AsyncFunction version
      } catch (t: Throwable) {
        val durUs = (System.nanoTime() - startNs) / 1000L
        logKt("ERROR", corrId, "getCoreVersion", "ERROR", "error=${t.message} duration_us=$durUs")
        throw CodedException("ERR_RUST", t.message ?: "Failed to read version", t)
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

    AsyncFunction("appendClientLog") { formattedLine: String ->
      Log.d(LOG_TAG, formattedLine)
      writeLogFile(formattedLine)
      return@AsyncFunction true
    }

    AsyncFunction("emitMachineResult") { jsonPayload: String ->
      val line = "PHASE0_RESULT $jsonPayload"
      Log.i(LOG_TAG, line)
      writeLogFile(line)
      return@AsyncFunction true
    }
  }
}
