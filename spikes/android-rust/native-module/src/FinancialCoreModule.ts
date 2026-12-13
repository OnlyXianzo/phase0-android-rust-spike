import { NativeModule, requireNativeModule } from 'expo';

export type PingResponse = {
  reply: string;
  jnaVersion: string;
  pointerSize: number;
  abiList: string;
};

export type KeystoreDbInfo = {
  dbPath: string;
  keyCreated: boolean;
  keyAlias: string;
  keyFingerprint: string;
  wrappedFilePath: string;
  isEncrypted: boolean;
  magicHexPrefix: string;
  cipherVersion: string;
  balancePaise: string;
};

export type TransactionItem = {
  id: string;
  amountPaise: string;
  description: string;
  idempotencyKey: string;
  createdAtMs: number;
  updatedAtMs: number;
};

export type KeyRejectionCheck = {
  rejected: boolean;
  errorType: string;
  errorMessage: string;
};

export type DeleteKeyResult = {
  fileDeleted: boolean;
  aliasDeleted: boolean;
  wrappedFilePath: string;
};

export type LaunchConfig = {
  autoRunTests: boolean;
  verifyPersistence: boolean;
  logPath: string;
};

export type FinancialCoreEvents = {
  onLog: (event: { line: string }) => void;
};

declare class FinancialCoreNativeModule extends NativeModule<FinancialCoreEvents> {
  ping(message: string, corrId: string): Promise<PingResponse>;
  getCoreVersion(corrId: string): Promise<string>;
  initDbWithKeystore(corrId: string): Promise<KeystoreDbInfo>;
  closeDb(corrId: string): Promise<boolean>;
  addTransaction(
    amountPaiseStr: string,
    description: string,
    idempotencyKey: string,
    corrId: string
  ): Promise<TransactionItem>;
  updateTransaction(
    id: string,
    amountPaiseStr: string,
    description: string,
    corrId: string
  ): Promise<TransactionItem>;
  deleteTransaction(id: string, corrId: string): Promise<boolean>;
  listTransactions(corrId: string): Promise<TransactionItem[]>;
  getBalance(corrId: string): Promise<string>;
  resetAll(corrId: string): Promise<string>;
  openWithWrongKey(corrId: string): Promise<KeyRejectionCheck>;
  openWithoutKey(corrId: string): Promise<KeyRejectionCheck>;
  deleteStoredKeyForTest(corrId: string): Promise<DeleteKeyResult>;
  hasStoredKey(): Promise<boolean>;
  getProcessPssKb(): Promise<number>;
  copyToClipboard(text: string, corrId: string): Promise<number>;
  getLaunchConfig(): Promise<LaunchConfig>;
  getRecentLogs(): Promise<string[]>;
  clearLogs(): Promise<boolean>;
  appendClientLog(formattedLine: string): Promise<boolean>;
  emitMachineResult(tagPrefix: string, jsonPayload: string): Promise<boolean>;
}

export default requireNativeModule<FinancialCoreNativeModule>('FinancialCore');
