import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  Pressable,
  ScrollView,
  type ScrollViewInstance,
  StyleSheet,
  Text,
  TextInput,
  View,
} from 'react-native';
import { StatusBar } from 'expo-status-bar';
import FinancialCore, { type TransactionItem } from 'financial-core-module';
import {
  formatPaiseForInput,
  formatPaiseToRupees,
  parseRupeesToPaiseStr,
} from './src/money';

type TestStatus = 'PASS' | 'FAIL' | 'NOT-RUN';
type TestResultItem = {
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

function logColorForLine(line: string): string {
  if (line.includes('[ERROR]')) return '#f87171';
  if (line.includes('[WARN]')) return '#fbbf24';
  if (line.includes('[INFO]')) return '#38bdf8';
  return '#cbd5e1';
}

export default function App() {
  const [balancePaise, setBalancePaise] = useState<string>('0');
  const [transactions, setTransactions] = useState<TransactionItem[]>([]);
  const [amountInput, setAmountInput] = useState<string>('');
  const [descInput, setDescInput] = useState<string>('');
  const [editingId, setEditingId] = useState<string | null>(null);
  const [statusBanner, setStatusBanner] = useState<string>('Initializing...');
  const [logs, setLogs] = useState<string[]>([]);
  const [layerFilter, setLayerFilter] = useState<'ALL' | 'JS' | 'KT' | 'RUST'>('ALL');
  const [running, setRunning] = useState<boolean>(false);
  const [results, setResults] = useState<TestResultItem[]>([
    { id: '1_abi', name: '1. Rust Android ARM64/x86_64 loaded', status: 'NOT-RUN', detail: '' },
    { id: '2_ping', name: '2. RN -> Kotlin -> UniFFI -> Rust round-trip', status: 'NOT-RUN', detail: '' },
    { id: '3_sqlcipher', name: '3. Encrypted SQLite DB header check', status: 'NOT-RUN', detail: '' },
    { id: '4_keystore', name: '4. Android Keystore AES-256-GCM key wrap', status: 'NOT-RUN', detail: '' },
    { id: '5_crud', name: '5. Create / Read / Edit / Delete txns', status: 'NOT-RUN', detail: '' },
    { id: '6_math', name: '6. Exact paise math & overflow rejection', status: 'NOT-RUN', detail: '' },
    { id: '8_bad_key', name: '8. Wrong/missing key clean rejection', status: 'NOT-RUN', detail: '' },
  ]);

  const logScrollRef = useRef<ScrollViewInstance | null>(null);
  const balanceRenderCountRef = useRef(0);
  const listRenderCountRef = useRef(0);

  const pushLog = useCallback((line: string) => {
    setLogs((prev) => [...prev.slice(-600), line]);
    FinancialCore.appendClientLog(line).catch(() => {});
  }, []);

  useEffect(() => {
    balanceRenderCountRef.current += 1;
    pushLog(
      formatJsLog(
        'DEBUG',
        'ui',
        'renderBalance',
        'STEP',
        `renderCount=${balanceRenderCountRef.current}`
      )
    );
  }, [balancePaise, pushLog]);

  useEffect(() => {
    listRenderCountRef.current += 1;
    pushLog(
      formatJsLog(
        'DEBUG',
        'ui',
        'renderList',
        'STEP',
        `rowCount=${transactions.length} renderCount=${listRenderCountRef.current}`
      )
    );
  }, [transactions, pushLog]);

  useEffect(() => {
    let active = true;
    FinancialCore.getRecentLogs()
      .then((initial) => {
        if (active && initial.length > 0) {
          setLogs((prev) => [...initial.slice(-600), ...prev].slice(-600));
        }
      })
      .catch(() => {});

    const sub = FinancialCore.addListener('onLog', (event) => {
      if (!active) return;
      setLogs((prev) => {
        if (prev[prev.length - 1] === event.line) return prev;
        return [...prev.slice(-600), event.line];
      });
    });

    return () => {
      active = false;
      sub.remove();
    };
  }, []);

  const traced = useCallback(
    async <T,>(
      corrId: string,
      fnName: string,
      argsSummary: string,
      fn: () => Promise<T>
    ): Promise<T> => {
      const start = Date.now();
      pushLog(formatJsLog('DEBUG', corrId, fnName, 'ENTER', argsSummary));
      try {
        const res = await fn();
        const durUs = (Date.now() - start) * 1000;
        pushLog(formatJsLog('DEBUG', corrId, fnName, 'EXIT', `duration_us=${durUs}`));
        return res;
      } catch (err) {
        const durUs = (Date.now() - start) * 1000;
        const msg = err instanceof Error ? err.message : String(err);
        pushLog(
          formatJsLog('ERROR', corrId, fnName, 'ERROR', `err=${msg} duration_us=${durUs}`)
        );
        throw err;
      }
    },
    [pushLog]
  );

  const refreshFromRust = useCallback(
    async (corrId: string) => {
      const bal = await traced(corrId, 'getBalance', '', () =>
        FinancialCore.getBalance(corrId)
      );
      const list = await traced(corrId, 'listTransactions', '', () =>
        FinancialCore.listTransactions(corrId)
      );
      setBalancePaise(bal);
      setTransactions(list);
      pushLog(
        formatJsLog(
          'INFO',
          corrId,
          'refreshFromRust',
          'STEP',
          `stateUpdated balancePaise=${bal} txCount=${list.length}`
        )
      );
      return { bal, list };
    },
    [pushLog, traced]
  );

  const handleSubmitTransaction = useCallback(async () => {
    const corrId = nextCorrId(editingId ? 'edit' : 'add');
    pushLog(
      formatJsLog(
        'INFO',
        corrId,
        'onPressSubmit',
        'STEP',
        `mode=${editingId ? 'edit' : 'add'}`
      )
    );
    try {
      const paiseStr = parseRupeesToPaiseStr(amountInput);
      if (editingId) {
        await traced(
          corrId,
          'updateTransaction',
          `id=${editingId} amountPaise=${paiseStr}`,
          () => FinancialCore.updateTransaction(editingId, paiseStr, descInput, corrId)
        );
        setEditingId(null);
      } else {
        const idemp = `ui-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
        await traced(
          corrId,
          'addTransaction',
          `amountPaise=${paiseStr} idemp=${idemp}`,
          () => FinancialCore.addTransaction(paiseStr, descInput, idemp, corrId)
        );
      }
      setAmountInput('');
      setDescInput('');
      setStatusBanner('Transaction saved in encrypted Rust DB');
      await refreshFromRust(corrId);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setStatusBanner(`Error: ${msg}`);
    }
  }, [amountInput, descInput, editingId, pushLog, refreshFromRust, traced]);

  const handleDelete = useCallback(
    async (id: string) => {
      const corrId = nextCorrId('del');
      pushLog(formatJsLog('INFO', corrId, 'onPressDelete', 'STEP', `id=${id}`));
      try {
        await traced(corrId, 'deleteTransaction', `id=${id}`, () =>
          FinancialCore.deleteTransaction(id, corrId)
        );
        if (editingId === id) {
          setEditingId(null);
          setAmountInput('');
          setDescInput('');
        }
        setStatusBanner('Deleted transaction');
        await refreshFromRust(corrId);
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        setStatusBanner(`Delete error: ${msg}`);
      }
    },
    [editingId, pushLog, refreshFromRust, traced]
  );

  const handleReset = useCallback(async () => {
    const corrId = nextCorrId('reset');
    pushLog(formatJsLog('INFO', corrId, 'onPressReset', 'STEP', 'resetting DB'));
    try {
      await traced(corrId, 'resetAll', '', () => FinancialCore.resetAll(corrId));
      setEditingId(null);
      setAmountInput('');
      setDescInput('');
      setStatusBanner('Reset to opening balance ₹1,000.00');
      await refreshFromRust(corrId);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setStatusBanner(`Reset error: ${msg}`);
    }
  }, [pushLog, refreshFromRust, traced]);

  const runAllChecks = useCallback(async () => {
    if (running) return;
    setRunning(true);
    const corrId = nextCorrId('test');
    pushLog(formatJsLog('INFO', corrId, 'runAllChecks', 'STEP', 'starting acceptance tests'));

    const items: TestResultItem[] = [];
    try {
      const pingRes = await traced(corrId, 'ping', 'msg="hello-phase0"', () =>
        FinancialCore.ping('hello-phase0', corrId)
      );
      const verStr = await traced(corrId, 'getCoreVersion', '', () =>
        FinancialCore.getCoreVersion(corrId)
      );

      items.push({
        id: '1_abi',
        name: '1. Rust Android ARM64/x86_64 loaded',
        status: pingRes.jnaVersion && pingRes.pointerSize > 0 ? 'PASS' : 'FAIL',
        detail: `${verStr} abis=${pingRes.abiList} jna=${pingRes.jnaVersion}`,
      });
      items.push({
        id: '2_ping',
        name: '2. RN -> Kotlin -> UniFFI -> Rust round-trip',
        status: pingRes.reply === 'pong:hello-phase0:rust-ok' ? 'PASS' : 'FAIL',
        detail: pingRes.reply,
      });

      const dbInfo = await traced(corrId, 'initDbWithKeystore', '', () =>
        FinancialCore.initDbWithKeystore(corrId)
      );
      items.push({
        id: '3_sqlcipher',
        name: '3. Encrypted SQLite DB header check',
        status: dbInfo.isEncrypted ? 'PASS' : 'FAIL',
        detail: `encrypted=${dbInfo.isEncrypted} magic=${dbInfo.magicHexPrefix} cipher=${dbInfo.cipherVersion}`,
      });

      // Verify Keystore reload after close
      await traced(corrId, 'closeDb', '', () => FinancialCore.closeDb(corrId));
      const reloadInfo = await traced(corrId, 'initDbWithKeystore', 'reload', () =>
        FinancialCore.initDbWithKeystore(corrId)
      );
      items.push({
        id: '4_keystore',
        name: '4. Android Keystore AES-256-GCM key wrap',
        status:
          !reloadInfo.keyCreated && reloadInfo.keyFingerprint === dbInfo.keyFingerprint
            ? 'PASS'
            : 'FAIL',
        detail: `alias=${reloadInfo.keyAlias} fp=${reloadInfo.keyFingerprint} reloaded=${!reloadInfo.keyCreated}`,
      });

      // CRUD check
      await traced(corrId, 'resetAll', '', () => FinancialCore.resetAll(corrId));
      const tx1 = await traced(corrId, 'addTransaction', '1234', () =>
        FinancialCore.addTransaction('1234', 'Tea & snacks', 'crud-1', corrId)
      );
      const tx2 = await traced(corrId, 'updateTransaction', '2500', () =>
        FinancialCore.updateTransaction(tx1.id, '2500', 'Lunch', corrId)
      );
      const afterUpd = await traced(corrId, 'getBalance', '', () =>
        FinancialCore.getBalance(corrId)
      );
      await traced(corrId, 'deleteTransaction', `id=${tx2.id}`, () =>
        FinancialCore.deleteTransaction(tx2.id, corrId)
      );
      const afterDel = await traced(corrId, 'getBalance', '', () =>
        FinancialCore.getBalance(corrId)
      );
      items.push({
        id: '5_crud',
        name: '5. Create / Read / Edit / Delete txns',
        status: afterUpd === '102500' && afterDel === '100000' ? 'PASS' : 'FAIL',
        detail: `afterUpd=${afterUpd} afterDel=${afterDel}`,
      });

      // Exact money math + 10x0.10 + overflow
      await traced(corrId, 'resetAll', '', () => FinancialCore.resetAll(corrId));
      await FinancialCore.addTransaction(
        parseRupeesToPaiseStr('1000.10'),
        'm1',
        'math-1',
        corrId
      );
      await FinancialCore.addTransaction(
        parseRupeesToPaiseStr('2000.20'),
        'm2',
        'math-2',
        corrId
      );
      await FinancialCore.addTransaction(
        parseRupeesToPaiseStr('0.01'),
        'm3',
        'math-3',
        corrId
      );
      const sum1 = await FinancialCore.getBalance(corrId);

      await FinancialCore.resetAll(corrId);
      for (let i = 0; i < 10; i += 1) {
        await FinancialCore.addTransaction(
          parseRupeesToPaiseStr('0.10'),
          `dime-${i}`,
          `dime-${i}`,
          corrId
        );
      }
      const sum10 = await FinancialCore.getBalance(corrId);
      let overflowRejected = false;
      try {
        await FinancialCore.addTransaction(
          '9223372036854775807',
          'overflow',
          'overflow-1',
          corrId
        );
      } catch {
        overflowRejected = true;
      }
      items.push({
        id: '6_math',
        name: '6. Exact paise math & overflow rejection',
        status:
          sum1 === '400031' && sum10 === '100100' && overflowRejected ? 'PASS' : 'FAIL',
        detail: `sum1=${sum1} sum10=${sum10} overflowRejected=${overflowRejected}`,
      });

      const wrongKeyRes = await traced(corrId, 'openWithWrongKey', '', () =>
        FinancialCore.openWithWrongKey(corrId)
      );
      const noKeyRes = await traced(corrId, 'openWithoutKey', '', () =>
        FinancialCore.openWithoutKey(corrId)
      );
      items.push({
        id: '8_bad_key',
        name: '8. Wrong/missing key clean rejection',
        status: wrongKeyRes.rejected && noKeyRes.rejected ? 'PASS' : 'FAIL',
        detail: `wrong=${wrongKeyRes.errorType} missing=${noKeyRes.errorType}`,
      });

      await FinancialCore.resetAll(corrId);
      await refreshFromRust(corrId);
      setStatusBanner('Slice 3 checks completed');
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setStatusBanner(`Test error: ${msg}`);
    }

    setResults(items);
    const passed = items.filter((i) => i.status === 'PASS').length;
    const failed = items.filter((i) => i.status === 'FAIL').length;
    const payload = JSON.stringify({ slice: 3, passed, failed, items });
    console.log(`PHASE0_RESULT ${payload}`);
    await FinancialCore.emitMachineResult('PHASE0_RESULT', payload).catch(() => {});
    setRunning(false);
  }, [pushLog, refreshFromRust, running, traced]);

  const handleCopyLogs = useCallback(async () => {
    const corrId = nextCorrId('copy');
    pushLog(formatJsLog('INFO', corrId, 'onPressCopyLogs', 'STEP', `lines=${logs.length}`));
    try {
      const copied = await traced(corrId, 'copyToClipboard', `lines=${logs.length}`, () =>
        FinancialCore.copyToClipboard(logs.join('\n'), corrId)
      );
      setStatusBanner(`Copied ${copied} bytes to clipboard`);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setStatusBanner(`Copy error: ${msg}`);
    }
  }, [logs, pushLog, traced]);

  const handleClearLogs = useCallback(async () => {
    const corrId = nextCorrId('clear');
    await FinancialCore.clearLogs().catch(() => {});
    setLogs([formatJsLog('INFO', corrId, 'onPressClearLogs', 'STEP', 'log viewer cleared')]);
  }, []);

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
            `autoRunTests=${cfg.autoRunTests} verifyPersistence=${cfg.verifyPersistence} logPath=${cfg.logPath}`
          )
        );
        const info = await traced(corrId, 'initDbWithKeystore', 'boot', () =>
          FinancialCore.initDbWithKeystore(corrId)
        );
        setStatusBanner(
          `Keystore DB open (fp=${info.keyFingerprint}, cipher=${info.cipherVersion})`
        );
        await refreshFromRust(corrId);
        if (cfg.autoRunTests) {
          await runAllChecks();
        }
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        setStatusBanner(`Boot error: ${msg}`);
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
      <View style={styles.balanceCard}>
        <Text style={styles.balanceLabel}>Wallet Balance (Rust SQLCipher)</Text>
        <Text style={styles.balanceValue}>{formatPaiseToRupees(balancePaise)}</Text>
        <Text style={styles.statusText}>{statusBanner}</Text>
      </View>

      <View style={styles.formRow}>
        <TextInput
          style={[styles.input, styles.amountInput]}
          placeholder="Amount ₹ (e.g. 12.34 or -50)"
          value={amountInput}
          onChangeText={setAmountInput}
          keyboardType="numbers-and-punctuation"
        />
        <TextInput
          style={[styles.input, styles.descInput]}
          placeholder="Description (<=200 chars)"
          value={descInput}
          onChangeText={setDescInput}
        />
        <Pressable style={styles.primaryBtn} onPress={() => void handleSubmitTransaction()}>
          <Text style={styles.primaryBtnText}>{editingId ? 'Save' : 'Add'}</Text>
        </Pressable>
      </View>

      <View style={styles.actionBar}>
        <Pressable style={styles.actionBtn} onPress={() => void handleReset()}>
          <Text style={styles.actionBtnText}>Reset</Text>
        </Pressable>
        <Pressable
          style={[styles.actionBtn, running && styles.btnDisabled]}
          onPress={() => void runAllChecks()}
          disabled={running}
        >
          <Text style={styles.actionBtnText}>{running ? 'Running...' : 'Run all tests'}</Text>
        </Pressable>
        <Pressable
          style={styles.actionBtn}
          onPress={() => setStatusBanner('Benchmarks added in Slice 4')}
        >
          <Text style={styles.actionBtnText}>Run benchmarks</Text>
        </Pressable>
        <Pressable style={styles.actionBtn} onPress={() => void handleCopyLogs()}>
          <Text style={styles.actionBtnText}>Copy logs</Text>
        </Pressable>
        <Pressable style={styles.actionBtn} onPress={() => void handleClearLogs()}>
          <Text style={styles.actionBtnText}>Clear logs</Text>
        </Pressable>
      </View>

      <Text style={styles.sectionTitle}>Transactions ({transactions.length})</Text>
      <ScrollView style={styles.txnList}>
        {transactions.length === 0 ? (
          <Text style={styles.emptyText}>No transactions yet (opening ₹1,000.00)</Text>
        ) : (
          transactions.map((tx) => (
            <View key={tx.id} style={styles.txnRow}>
              <View style={styles.txnMeta}>
                <Text style={styles.txnDesc}>{tx.description}</Text>
                <Text style={styles.txnAmount}>{formatPaiseToRupees(tx.amountPaise)}</Text>
              </View>
              <View style={styles.txnBtns}>
                <Pressable
                  style={styles.smallBtn}
                  onPress={() => {
                    setEditingId(tx.id);
                    setAmountInput(formatPaiseForInput(tx.amountPaise));
                    setDescInput(tx.description);
                  }}
                >
                  <Text style={styles.smallBtnText}>Edit</Text>
                </Pressable>
                <Pressable
                  style={[styles.smallBtn, styles.delBtn]}
                  onPress={() => void handleDelete(tx.id)}
                >
                  <Text style={styles.smallBtnText}>Delete</Text>
                </Pressable>
              </View>
            </View>
          ))
        )}
      </ScrollView>

      <Text style={styles.sectionTitle}>Acceptance Checks</Text>
      <ScrollView style={styles.resultsBox}>
        {results.map((item) => (
          <View key={item.id} style={styles.testRow}>
            <Text
              style={[
                styles.badge,
                item.status === 'PASS'
                  ? styles.pass
                  : item.status === 'FAIL'
                    ? styles.fail
                    : styles.notRun,
              ]}
            >
              {item.status}
            </Text>
            <View style={styles.testBody}>
              <Text style={styles.testName}>{item.name}</Text>
              {item.detail ? <Text style={styles.testDetail}>{item.detail}</Text> : null}
            </View>
          </View>
        ))}
      </ScrollView>

      <View style={styles.logHeader}>
        <Text style={styles.sectionTitle}>Logs ({visibleLogs.length})</Text>
        <View style={styles.filterRow}>
          {(['ALL', 'JS', 'KT', 'RUST'] as const).map((layer) => (
            <Pressable
              key={layer}
              onPress={() => setLayerFilter(layer)}
              style={[styles.filterBtn, layerFilter === layer && styles.filterBtnActive]}
            >
              <Text
                style={[styles.filterText, layerFilter === layer && styles.filterTextActive]}
              >
                {layer}
              </Text>
            </Pressable>
          ))}
        </View>
      </View>

      <ScrollView
        ref={logScrollRef}
        style={styles.logBox}
        onContentSizeChange={() => logScrollRef.current?.scrollToEnd({ animated: false })}
      >
        {visibleLogs.map((line, idx) => (
          <Text key={idx} style={[styles.logLine, { color: logColorForLine(line) }]}>
            {line}
          </Text>
        ))}
      </ScrollView>
    </View>
  );
}

const styles = StyleSheet.create({
  container: { flex: 1, paddingTop: 38, paddingHorizontal: 10, paddingBottom: 10, backgroundColor: '#f8fafc' },
  balanceCard: { backgroundColor: '#0f172a', padding: 10, borderRadius: 8, marginBottom: 8 },
  balanceLabel: { color: '#94a3b8', fontSize: 11 },
  balanceValue: { color: '#ffffff', fontSize: 26, fontWeight: '700' },
  statusText: { color: '#38bdf8', fontSize: 10, marginTop: 2 },
  formRow: { flexDirection: 'row', gap: 6, marginBottom: 8 },
  input: { backgroundColor: '#ffffff', borderWidth: 1, borderColor: '#cbd5e1', borderRadius: 6, paddingHorizontal: 8, paddingVertical: 6, fontSize: 12 },
  amountInput: { width: 105 },
  descInput: { flex: 1 },
  primaryBtn: { backgroundColor: '#2563eb', borderRadius: 6, paddingHorizontal: 12, justifyContent: 'center' },
  primaryBtnText: { color: '#ffffff', fontWeight: '700', fontSize: 12 },
  actionBar: { flexDirection: 'row', flexWrap: 'wrap', gap: 5, marginBottom: 8 },
  actionBtn: { backgroundColor: '#1e293b', paddingHorizontal: 8, paddingVertical: 6, borderRadius: 5 },
  actionBtnText: { color: '#ffffff', fontSize: 11, fontWeight: '600' },
  btnDisabled: { opacity: 0.6 },
  sectionTitle: { fontSize: 12, fontWeight: '700', color: '#0f172a', marginBottom: 4 },
  txnList: { maxHeight: 110, backgroundColor: '#ffffff', borderRadius: 6, borderWidth: 1, borderColor: '#e2e8f0', paddingHorizontal: 8, marginBottom: 8 },
  emptyText: { fontSize: 11, color: '#64748b', paddingVertical: 8 },
  txnRow: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', paddingVertical: 5, borderBottomWidth: 1, borderBottomColor: '#f1f5f9' },
  txnMeta: { flex: 1, marginRight: 6 },
  txnDesc: { fontSize: 12, fontWeight: '600', color: '#0f172a' },
  txnAmount: { fontSize: 11, color: '#334155' },
  txnBtns: { flexDirection: 'row', gap: 4 },
  smallBtn: { backgroundColor: '#475569', paddingHorizontal: 8, paddingVertical: 4, borderRadius: 4 },
  delBtn: { backgroundColor: '#b91c1c' },
  smallBtnText: { color: '#ffffff', fontSize: 10, fontWeight: '600' },
  resultsBox: { maxHeight: 115, backgroundColor: '#ffffff', borderRadius: 6, borderWidth: 1, borderColor: '#e2e8f0', padding: 6, marginBottom: 8 },
  testRow: { flexDirection: 'row', alignItems: 'flex-start', marginBottom: 4 },
  badge: { fontSize: 10, fontWeight: '700', paddingHorizontal: 5, paddingVertical: 1, borderRadius: 3, marginRight: 6, overflow: 'hidden' },
  pass: { backgroundColor: '#dcfce7', color: '#166534' },
  fail: { backgroundColor: '#fee2e2', color: '#991b1b' },
  notRun: { backgroundColor: '#e2e8f0', color: '#475569' },
  testBody: { flex: 1 },
  testName: { fontSize: 11, fontWeight: '600', color: '#0f172a' },
  testDetail: { fontSize: 10, color: '#475569' },
  logHeader: { flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center', marginBottom: 4 },
  filterRow: { flexDirection: 'row', gap: 4 },
  filterBtn: { paddingHorizontal: 8, paddingVertical: 3, borderRadius: 4, backgroundColor: '#e2e8f0' },
  filterBtnActive: { backgroundColor: '#0f172a' },
  filterText: { fontSize: 10, fontWeight: '700', color: '#334155' },
  filterTextActive: { color: '#ffffff' },
  logBox: { flex: 1, backgroundColor: '#0f172a', borderRadius: 6, padding: 6 },
  logLine: { fontFamily: 'monospace', fontSize: 9, marginBottom: 2 },
});
