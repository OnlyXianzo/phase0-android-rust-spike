import { NativeModule, requireNativeModule } from 'expo';

export type PingResponse = {
  reply: string;
  jnaVersion: string;
  pointerSize: number;
  abiList: string;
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
  getLaunchConfig(): Promise<LaunchConfig>;
  appendClientLog(formattedLine: string): Promise<boolean>;
  emitMachineResult(jsonPayload: string): Promise<boolean>;
}

export default requireNativeModule<FinancialCoreNativeModule>('FinancialCore');
