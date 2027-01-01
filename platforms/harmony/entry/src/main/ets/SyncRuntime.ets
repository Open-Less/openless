import { connection } from '@kit.NetworkKit';
import nativeHost from 'libopenless_harmony.so';

export interface SyncStatus {
  mode: string; state: string; scopes: string[]; deviceId?: string; vaultAddress?: string; remotePin?: string;
  errorCode?: string; warningCode?: string; pendingChanges: number; conflictCount: number;
}
interface StatusReply { ok: boolean; value: SyncStatus; error?: string; }
interface SyncEvent { type: string; payload: SyncStatus | number; }
interface EventBatch { events: SyncEvent[]; localChanged: boolean; }
interface EventReply { ok: boolean; value: EventBatch; }
type Invoke = (command: string, args: string) => Promise<string>;

class MainSyncRuntime {
  private invoke?: Invoke;
  private network?: connection.NetConnection;
  private timer?: number;
  private wake?: number;
  private draining: boolean = false;
  private running: boolean = false;
  private visible: boolean = true;
  onChange?: (type: string, payload: SyncStatus | number) => void;

  attach(invoke: Invoke): void {
    this.invoke = invoke;
    if (!this.network) {
      try {
        this.network = connection.createNetConnection();
        this.network.on('netAvailable', () => { this.schedule(1500); });
        this.network.register(() => {});
      } catch (_) { this.network = undefined; }
    }
    if (this.visible) this.resume();
  }
  detach(): void {
    this.pause();
    try { this.network?.unregister(() => {}); } catch (_) {}
    this.network = undefined;
    this.invoke = undefined;
    this.onChange = undefined;
  }
  resume(): void {
    this.visible = true;
    if (!this.invoke) return;
    this.schedule(1500);
    if (this.timer === undefined) this.timer = setInterval(() => { this.drain(); }, 1250);
  }
  pause(): void {
    this.visible = false;
    if (this.wake !== undefined) clearTimeout(this.wake);
    if (this.timer !== undefined) clearInterval(this.timer);
    this.wake = undefined;
    this.timer = undefined;
  }
  private schedule(delay: number): void {
    if (!this.visible) return;
    if (this.wake !== undefined) clearTimeout(this.wake);
    this.wake = setTimeout(() => { this.run(); }, delay);
  }
  private async drain(): Promise<void> {
    if (this.draining) return;
    this.draining = true;
    try {
      const batch: EventReply = JSON.parse(await nativeHost.syncAsync('__drain_sync_events', '{}'));
      if (!batch.ok) return;
      for (const event of batch.value.events) {
        if (event.type === 'sync_state_changed' || event.type === 'sync_conflicts_changed') {
          this.onChange?.(event.type, event.payload);
        }
      }
      if (batch.value.localChanged) this.schedule(2200);
    } catch (_) {
      this.schedule(10000);
    } finally { this.draining = false; }
  }
  private async run(): Promise<void> {
    if (!this.visible || !this.invoke) return;
    if (this.running) { this.schedule(5000); return; }
    this.running = true;
    try {
      const reply: StatusReply = JSON.parse(await nativeHost.syncAsync('syncStatus', '{}'));
      if (!reply.ok || !reply.value.deviceId || reply.value.mode === 'Disabled') return;
      const status = reply.value;
      if (status.state === 'Syncing') { this.schedule(5000); return; }
      if (status.state !== 'Ready' && status.state !== 'Conflict' &&
        !['transport_failed', 'busy', 'runtime_busy'].includes(status.errorCode || '')) return;
      const result: StatusReply = JSON.parse(await this.invoke('syncNow', '{}'));
      if (!result.ok && ['busy', 'runtime_busy', 'transport_failed'].includes(result.error || '')) this.schedule(30000);
    } catch (_) {
      this.schedule(30000);
    } finally { this.running = false; }
  }
}

export const mainSync = new MainSyncRuntime();
