import { NativeModule, requireNativeModule } from 'expo';

export type PingResponse = {
  reply: string;
  jnaVersion: string;
  pointerSize: number;
  abiList: string;
};

export type DbHeaderCheck = {
  isEncrypted: boolean;
  magicHexPrefix: string;
  cipherVersion: string;
  openDurationUs: number;
  dbPath: string;
};

export type KeyRejectionResult = {
  wrongRejected: boolean;
  wrongMsg: string;
  emptyRejected: boolean;
  emptyMsg: string;
};

export type LaunchConfig = {
  autoRunTests: boolean;
  logPath: string;
};

export type FinancialCoreEvents = {
  onLog: (event: { line: string }) => void;
};

declare class FinancialCoreNativeModule extends NativeModule<FinancialCoreEvents> {
  ping(message: string, corrId: string): Promise<PingResponse>;
  getCoreVersion(corrId: string): Promise<string>;
  openDbWithHex(keyHex: string, corrId: string): Promise<string>;
  closeDb(corrId: string): Promise<boolean>;
  verifyDbEncrypted(corrId: string): Promise<DbHeaderCheck>;
  testWrongAndMissingKey(validKeyHex: string, corrId: string): Promise<KeyRejectionResult>;
  getLaunchConfig(): Promise<LaunchConfig>;
  getRecentLogs(): Promise<string[]>;
  clearLogs(): Promise<boolean>;
  appendClientLog(formattedLine: string): Promise<boolean>;
  emitMachineResult(jsonPayload: string): Promise<boolean>;
}

export default requireNativeModule<FinancialCoreNativeModule>('FinancialCore');
