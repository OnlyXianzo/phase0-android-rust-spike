import React, { useCallback, useEffect, useState } from 'react';
import { Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';
import { StatusBar } from 'expo-status-bar';
import FinancialCore from 'financial-core-module';

type TestStatus = 'PASS' | 'FAIL' | 'NOT-RUN';
type TestItem = {
  id: string;
  name: string;
  status: TestStatus;
  detail: string;
};

let corrCounter = 0;
function nextCorrId(prefix: string): string {
  corrCounter += 1;
  return `${prefix}-${Date.now().toString(36)}-${corrCounter}`;
}

function formatJsLog(
  level: 'DEBUG' | 'INFO' | 'WARN' | 'ERROR',
  corrId: string,
  fnName: string,
  event: 'ENTER' | 'EXIT' | 'ERROR' | 'STEP',
  details: string
): string {
  return `[${Date.now()}] [${level}] [LAYER:JS] [corr=${corrId}] App::${fnName} ${event} {${details}}`;
}

export default function App() {
  const [logs, setLogs] = useState<string[]>([]);
  const [results, setResults] = useState<TestItem[]>([
    { id: 'ping', name: 'JS -> Kotlin -> UniFFI -> Rust ping', status: 'NOT-RUN', detail: '' },
    { id: 'version', name: 'Rust version + JNA libjnidispatch loaded', status: 'NOT-RUN', detail: '' },
  ]);
  const [running, setRunning] = useState(false);

  const pushLog = useCallback((line: string) => {
    setLogs((prev) => [...prev.slice(-400), line]);
    FinancialCore.appendClientLog(line).catch(() => {});
  }, []);

  const traced = useCallback(
    async <T,>(corrId: string, fnName: string, details: string, fn: () => Promise<T>): Promise<T> => {
      const start = Date.now();
      pushLog(formatJsLog('DEBUG', corrId, fnName, 'ENTER', details));
      try {
        const res = await fn();
        const durUs = (Date.now() - start) * 1000;
        pushLog(formatJsLog('DEBUG', corrId, fnName, 'EXIT', `duration_us=${durUs}`));
        return res;
      } catch (err) {
        const durUs = (Date.now() - start) * 1000;
        const msg = err instanceof Error ? err.message : String(err);
        pushLog(formatJsLog('ERROR', corrId, fnName, 'ERROR', `err=${msg} duration_us=${durUs}`));
        throw err;
      }
    },
    [pushLog]
  );

  const runSlice1Smoke = useCallback(async () => {
    if (running) return;
    setRunning(true);
    const corrId = nextCorrId('smoke1');
    pushLog(formatJsLog('INFO', corrId, 'runSlice1Smoke', 'STEP', 'starting slice 1 ping checks'));

    const items: TestItem[] = [];
    try {
      const pingRes = await traced(corrId, 'ping', 'msg="hello-phase0"', () =>
        FinancialCore.ping('hello-phase0', corrId)
      );
      const pingOk = pingRes.reply === 'pong:hello-phase0:rust-ok';
      items.push({
        id: 'ping',
        name: 'JS -> Kotlin -> UniFFI -> Rust ping',
        status: pingOk ? 'PASS' : 'FAIL',
        detail: `reply=${pingRes.reply}`,
      });

      const versionStr = await traced(corrId, 'getCoreVersion', '', () =>
        FinancialCore.getCoreVersion(corrId)
      );
      const jnaOk = Boolean(pingRes.jnaVersion) && pingRes.pointerSize > 0;
      items.push({
        id: 'version',
        name: 'Rust version + JNA libjnidispatch loaded',
        status: jnaOk ? 'PASS' : 'FAIL',
        detail: `${versionStr} jna=${pingRes.jnaVersion} ptr=${pingRes.pointerSize} abis=${pingRes.abiList}`,
      });
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      items.push({
        id: 'ping',
        name: 'JS -> Kotlin -> UniFFI -> Rust ping',
        status: 'FAIL',
        detail: msg,
      });
      items.push({
        id: 'version',
        name: 'Rust version + JNA libjnidispatch loaded',
        status: 'FAIL',
        detail: 'aborted after ping failure',
      });
    }

    setResults(items);
    const passed = items.filter((i) => i.status === 'PASS').length;
    const failed = items.filter((i) => i.status === 'FAIL').length;
    const payload = JSON.stringify({ slice: 1, passed, failed, items });
    console.log(`PHASE0_RESULT ${payload}`);
    await FinancialCore.emitMachineResult(payload).catch(() => {});
    setRunning(false);
  }, [pushLog, running, traced]);

  useEffect(() => {
    let mounted = true;
    (async () => {
      const corrId = nextCorrId('boot');
      try {
        const cfg = await FinancialCore.getLaunchConfig();
        if (!mounted) return;
        pushLog(
          formatJsLog(
            'INFO',
            corrId,
            'boot',
            'STEP',
            `autoRunTests=${cfg.autoRunTests} logPath=${cfg.logPath}`
          )
        );
        if (cfg.autoRunTests) {
          await runSlice1Smoke();
        }
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        pushLog(formatJsLog('ERROR', corrId, 'boot', 'ERROR', msg));
      }
    })();
    return () => {
      mounted = false;
    };
    // Run once on mount
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <View style={styles.container}>
      <StatusBar style="dark" />
      <Text style={styles.title}>Phase 0 Spike — Slice 1 (Ping)</Text>
      <Pressable
        style={[styles.btn, running && styles.btnDisabled]}
        onPress={() => void runSlice1Smoke()}
        disabled={running}
      >
        <Text style={styles.btnText}>{running ? 'Running...' : 'Run Slice 1 Ping'}</Text>
      </Pressable>

      <View style={styles.section}>
        <Text style={styles.sectionTitle}>Checks</Text>
        {results.map((item) => (
          <View key={item.id} style={styles.row}>
            <Text style={[styles.badge, item.status === 'PASS' ? styles.pass : item.status === 'FAIL' ? styles.fail : styles.notRun]}>
              {item.status}
            </Text>
            <View style={styles.rowBody}>
              <Text style={styles.rowName}>{item.name}</Text>
              {item.detail ? <Text style={styles.rowDetail}>{item.detail}</Text> : null}
            </View>
          </View>
        ))}
      </View>

      <Text style={styles.sectionTitle}>Logs</Text>
      <ScrollView style={styles.logBox}>
        {logs.map((line, idx) => (
          <Text key={idx} style={styles.logLine}>
            {line}
          </Text>
        ))}
      </ScrollView>
    </View>
  );
}

const styles = StyleSheet.create({
  container: { flex: 1, paddingTop: 44, paddingHorizontal: 14, paddingBottom: 16, backgroundColor: '#f8fafc' },
  title: { fontSize: 18, fontWeight: '700', marginBottom: 12, color: '#0f172a' },
  btn: { backgroundColor: '#0f172a', paddingVertical: 10, paddingHorizontal: 14, borderRadius: 6, alignItems: 'center', marginBottom: 12 },
  btnDisabled: { opacity: 0.6 },
  btnText: { color: '#ffffff', fontWeight: '600' },
  section: { marginBottom: 12, backgroundColor: '#ffffff', padding: 10, borderRadius: 6, borderWidth: 1, borderColor: '#e2e8f0' },
  sectionTitle: { fontSize: 14, fontWeight: '700', marginBottom: 6, color: '#1e293b' },
  row: { flexDirection: 'row', alignItems: 'flex-start', marginBottom: 6 },
  badge: { fontSize: 11, fontWeight: '700', paddingHorizontal: 6, paddingVertical: 2, borderRadius: 4, marginRight: 8, overflow: 'hidden' },
  pass: { backgroundColor: '#dcfce7', color: '#166534' },
  fail: { backgroundColor: '#fee2e2', color: '#991b1b' },
  notRun: { backgroundColor: '#e2e8f0', color: '#475569' },
  rowBody: { flex: 1 },
  rowName: { fontSize: 13, fontWeight: '600', color: '#0f172a' },
  rowDetail: { fontSize: 11, color: '#475569' },
  logBox: { flex: 1, backgroundColor: '#0f172a', borderRadius: 6, padding: 8 },
  logLine: { color: '#e2e8f0', fontFamily: 'monospace', fontSize: 10, marginBottom: 3 },
});
