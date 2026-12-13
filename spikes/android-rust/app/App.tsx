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

const SLICE2_HEX_KEY =
  '11223344556677889900aabbccddeeff11223344556677889900aabbccddeeff';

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
    { id: 'sqlcipher', name: 'SQLCipher DB encrypted header check', status: 'NOT-RUN', detail: '' },
    { id: 'wrong_key', name: 'Wrong & missing key cleanly rejected', status: 'NOT-RUN', detail: '' },
    { id: 'rust_logs', name: 'Rust LogSink callback interleaved in JS', status: 'NOT-RUN', detail: '' },
  ]);
  const [running, setRunning] = useState(false);
  const [layerFilter, setLayerFilter] = useState<'ALL' | 'JS' | 'KT' | 'RUST'>('ALL');

  const pushLog = useCallback((line: string) => {
    setLogs((prev) => [...prev.slice(-500), line]);
    FinancialCore.appendClientLog(line).catch(() => {});
  }, []);

  useEffect(() => {
    let active = true;
    FinancialCore.getRecentLogs()
      .then((initial) => {
        if (active && initial.length > 0) {
          setLogs((prev) => [...initial.slice(-500), ...prev].slice(-500));
        }
      })
      .catch(() => {});

    const sub = FinancialCore.addListener('onLog', (event) => {
      if (!active) return;
      setLogs((prev) => {
        if (prev[prev.length - 1] === event.line) return prev;
        return [...prev.slice(-500), event.line];
      });
    });

    return () => {
      active = false;
      sub.remove();
    };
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

  const runSlice2Checks = useCallback(async () => {
    if (running) return;
    setRunning(true);
    const corrId = nextCorrId('slice2');
    pushLog(formatJsLog('INFO', corrId, 'runSlice2Checks', 'STEP', 'starting slice 2 SQLCipher checks'));

    const items: TestItem[] = [];
    try {
      const pingRes = await traced(corrId, 'ping', 'msg="hello-phase0"', () =>
        FinancialCore.ping('hello-phase0', corrId)
      );
      items.push({
        id: 'ping',
        name: 'JS -> Kotlin -> UniFFI -> Rust ping',
        status: pingRes.reply === 'pong:hello-phase0:rust-ok' ? 'PASS' : 'FAIL',
        detail: `reply=${pingRes.reply}`,
      });

      const versionStr = await traced(corrId, 'getCoreVersion', '', () =>
        FinancialCore.getCoreVersion(corrId)
      );
      items.push({
        id: 'version',
        name: 'Rust version + JNA libjnidispatch loaded',
        status: pingRes.jnaVersion && pingRes.pointerSize > 0 ? 'PASS' : 'FAIL',
        detail: `${versionStr} jna=${pingRes.jnaVersion}`,
      });

      await traced(corrId, 'openDbWithHex', 'key_len=64 (redacted)', () =>
        FinancialCore.openDbWithHex(SLICE2_HEX_KEY, corrId)
      );

      const headerCheck = await traced(corrId, 'verifyDbEncrypted', '', () =>
        FinancialCore.verifyDbEncrypted(corrId)
      );
      items.push({
        id: 'sqlcipher',
        name: 'SQLCipher DB encrypted header check',
        status: headerCheck.isEncrypted && headerCheck.cipherVersion !== 'unknown' ? 'PASS' : 'FAIL',
        detail: `encrypted=${headerCheck.isEncrypted} magic=${headerCheck.magicHexPrefix} cipher=${headerCheck.cipherVersion}`,
      });

      const keyRej = await traced(corrId, 'testWrongAndMissingKey', '', () =>
        FinancialCore.testWrongAndMissingKey(SLICE2_HEX_KEY, corrId)
      );
      items.push({
        id: 'wrong_key',
        name: 'Wrong & missing key cleanly rejected',
        status: keyRej.wrongRejected && keyRej.emptyRejected ? 'PASS' : 'FAIL',
        detail: `wrong=${keyRej.wrongRejected} empty=${keyRej.emptyRejected}`,
      });

      const recent = await FinancialCore.getRecentLogs();
      const hasRustLogs = recent.some((l) => l.includes('[LAYER:RUST]'));
      items.push({
        id: 'rust_logs',
        name: 'Rust LogSink callback interleaved in JS',
        status: hasRustLogs ? 'PASS' : 'FAIL',
        detail: `recentCount=${recent.length} rustLogs=${recent.filter((l) => l.includes('[LAYER:RUST]')).length}`,
      });
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      items.push({
        id: 'fatal',
        name: 'Slice 2 execution error',
        status: 'FAIL',
        detail: msg,
      });
    }

    setResults(items);
    const passed = items.filter((i) => i.status === 'PASS').length;
    const failed = items.filter((i) => i.status === 'FAIL').length;
    const payload = JSON.stringify({ slice: 2, passed, failed, items });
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
          await runSlice2Checks();
        }
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        pushLog(formatJsLog('ERROR', corrId, 'boot', 'ERROR', msg));
      }
    })();
    return () => {
      mounted = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const visibleLogs =
    layerFilter === 'ALL' ? logs : logs.filter((l) => l.includes(`[LAYER:${layerFilter}]`));

  return (
    <View style={styles.container}>
      <StatusBar style="dark" />
      <Text style={styles.title}>Phase 0 Spike — Slice 2 (SQLCipher + LogSink)</Text>
      <Pressable
        style={[styles.btn, running && styles.btnDisabled]}
        onPress={() => void runSlice2Checks()}
        disabled={running}
      >
        <Text style={styles.btnText}>{running ? 'Running...' : 'Run Slice 2 Checks'}</Text>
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

      <View style={styles.filterRow}>
        {(['ALL', 'JS', 'KT', 'RUST'] as const).map((layer) => (
          <Pressable
            key={layer}
            onPress={() => setLayerFilter(layer)}
            style={[styles.filterBtn, layerFilter === layer && styles.filterBtnActive]}
          >
            <Text style={[styles.filterText, layerFilter === layer && styles.filterTextActive]}>
              {layer}
            </Text>
          </Pressable>
        ))}
      </View>

      <ScrollView style={styles.logBox}>
        {visibleLogs.map((line, idx) => (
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
  title: { fontSize: 18, fontWeight: '700', marginBottom: 10, color: '#0f172a' },
  btn: { backgroundColor: '#0f172a', paddingVertical: 10, paddingHorizontal: 14, borderRadius: 6, alignItems: 'center', marginBottom: 10 },
  btnDisabled: { opacity: 0.6 },
  btnText: { color: '#ffffff', fontWeight: '600' },
  section: { marginBottom: 10, backgroundColor: '#ffffff', padding: 10, borderRadius: 6, borderWidth: 1, borderColor: '#e2e8f0' },
  sectionTitle: { fontSize: 14, fontWeight: '700', marginBottom: 6, color: '#1e293b' },
  row: { flexDirection: 'row', alignItems: 'flex-start', marginBottom: 5 },
  badge: { fontSize: 11, fontWeight: '700', paddingHorizontal: 6, paddingVertical: 2, borderRadius: 4, marginRight: 8, overflow: 'hidden' },
  pass: { backgroundColor: '#dcfce7', color: '#166534' },
  fail: { backgroundColor: '#fee2e2', color: '#991b1b' },
  notRun: { backgroundColor: '#e2e8f0', color: '#475569' },
  rowBody: { flex: 1 },
  rowName: { fontSize: 13, fontWeight: '600', color: '#0f172a' },
  rowDetail: { fontSize: 11, color: '#475569' },
  filterRow: { flexDirection: 'row', gap: 6, marginBottom: 6 },
  filterBtn: { paddingHorizontal: 10, paddingVertical: 4, borderRadius: 4, backgroundColor: '#e2e8f0' },
  filterBtnActive: { backgroundColor: '#0f172a' },
  filterText: { fontSize: 11, fontWeight: '700', color: '#334155' },
  filterTextActive: { color: '#ffffff' },
  logBox: { flex: 1, backgroundColor: '#0f172a', borderRadius: 6, padding: 8 },
  logLine: { color: '#e2e8f0', fontFamily: 'monospace', fontSize: 10, marginBottom: 3 },
});
