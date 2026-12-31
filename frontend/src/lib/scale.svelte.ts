import { untrack } from 'svelte';
import { toast } from 'svelte-sonner';
import { controlDevicePort, getPrintingDevices, listenDeviceInput } from './api';
import { printing } from './printready.svelte';
import { desktop } from './desktop';
import { hasFeature, type DeviceInput, type PrintingDevice } from './types';

export type ScaleField = 'weight' | 'pieces' | 'unitWeight';

export interface ScalePrefs {
  f9Field: ScaleField;
  deductionG: number;
}

const STORAGE_KEY = 'annexprime:scale-settings';
// A scale reading older than this is treated as stale (e.g. port hung or unplugged) so F9 never inserts an old weight.
const LIVE_TIMEOUT_MS = 5000;

function loadPrefs(): ScalePrefs {
  const base: ScalePrefs = { f9Field: 'weight', deductionG: 0 };
  try {
    const raw = JSON.parse(localStorage.getItem(STORAGE_KEY) || '{}');
    const f9Field: ScaleField = raw.f9Field === 'pieces' || raw.f9Field === 'unitWeight' ? raw.f9Field : 'weight';
    const deductionG = typeof raw.deductionG === 'number' && Number.isFinite(raw.deductionG) && raw.deductionG >= 0 ? raw.deductionG : 0;
    return { f9Field, deductionG };
  } catch {
    return base;
  }
}

export function unitToMg(val: number, unit?: string): number {
  const u = (unit || '').toLowerCase();
  if (u === 'kg') return Math.round(val * 1_000_000);
  if (u === 'mg') return Math.round(val);
  if (u === 'ct') return Math.round(val * 200);
  return Math.round(val * 1000);
}

function numFrom(v?: { numericValue?: number; trimmedValue?: string } | null): number | null {
  if (!v) return null;
  if (typeof v.numericValue === 'number' && !Number.isNaN(v.numericValue)) return v.numericValue;
  if (v.trimmedValue) {
    const parsed = parseFloat(v.trimmedValue);
    if (!Number.isNaN(parsed)) return parsed;
  }
  return null;
}

class ScaleController {
  prefs = $state<ScalePrefs>(loadPrefs());
  lastInput = $state<DeviceInput | null>(null);
  lastReceivedAt = $state<number>(0);
  now = $state<number>(Date.now());
  connected = $state(false);
  portBusy = $state(false);

  private listeners = 0;
  private stopStream: (() => void) | null = null;
  private ticker: ReturnType<typeof setInterval> | null = null;
  private subscribers = new Set<(d: DeviceInput) => void>();
  // When this computer's own port last gave a reading straight from AnnexOne Desktop: the same reading coming back round the
  // server a moment later is not taken again.
  private localAt = 0;

  private hasOpenOnlinePort(deviceId?: string): boolean {
    if (!printing.devices.length) return true;
    if (deviceId) {
      const match = printing.devices.find(d => d.id === deviceId);
      if (match) return !!(match.connected && match.online && match.portConfig?.open);
    }
    return printing.devices.some(d => d.connected && d.online && d.portConfig?.open);
  }

  /** True only when a reading arrived recently and either came from this computer's own port (AnnexOne Desktop) or the live
   * stream is connected and the COM port is open and online. */
  get isLive(): boolean {
    if (!this.lastInput || this.lastReceivedAt <= 0) return false;
    if (this.now - this.lastReceivedAt > LIVE_TIMEOUT_MS) return false;
    if (this.lastInput.local) return true;
    return this.connected && this.hasOpenOnlinePort(this.lastInput.deviceId);
  }

  /** Whether a reading came from a scale on a port (this computer's, or one that is open and online), not typed on a page. */
  fromScale(d: DeviceInput): boolean {
    if (d.local) return true;
    const from = printing.devices.find(x => x.id === d.deviceId);
    return !!(from?.connected && from.online && from.portConfig?.open);
  }

  private feed(data: DeviceInput) {
    this.lastInput = data;
    this.lastReceivedAt = Date.now();
    this.now = this.lastReceivedAt;
    for (const cb of this.subscribers) cb(data);
  }

  savePrefs() {
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify({
        f9Field: this.prefs.f9Field,
        deductionG: Math.max(0, Number(this.prefs.deductionG) || 0),
      }));
    } catch { /* ignore storage errors */ }
  }

  get deductMg(): number {
    return Math.round(Math.max(0, Number(this.prefs.deductionG) || 0) * 1000);
  }

  applyDeduction(mg: number): number {
    return Math.max(0, mg - this.deductMg);
  }

  rawWeightMg(d?: DeviceInput | null): number | null {
    const src = d === undefined ? (this.isLive ? this.lastInput : null) : d;
    if (!src) return null;
    const fromVal = src.values?.find(v => v.field === 'weight');
    if (fromVal) {
      const n = numFrom(fromVal);
      if (n !== null) return unitToMg(n, fromVal.unit || src.unit);
    }
    if ((src.unit || '').toLowerCase() === 'pcs') return null;
    const n = numFrom(src);
    return n !== null ? unitToMg(n, src.unit) : null;
  }

  deductedWeightMg(d?: DeviceInput | null): number | null {
    const raw = this.rawWeightMg(d);
    return raw === null ? null : this.applyDeduction(raw);
  }

  unitWeightMg(d?: DeviceInput | null): number | null {
    const src = d === undefined ? (this.isLive ? this.lastInput : null) : d;
    if (!src?.values?.length) return null;
    const u = src.values.find(v => v.field === 'unitWeight');
    if (!u) return null;
    const n = numFrom(u);
    return n !== null ? unitToMg(n, u.unit || src.unit) : null;
  }

  piecesCount(d?: DeviceInput | null): number | null {
    const src = d === undefined ? (this.isLive ? this.lastInput : null) : d;
    if (!src) return null;
    const p = src.values?.find(v => v.field === 'pieces');
    if (p) {
      const n = numFrom(p);
      if (n !== null && n >= 0) return Math.round(n);
    }
    if ((src.unit || '').toLowerCase() === 'pcs') {
      const n = numFrom(src);
      if (n !== null && n >= 0) return Math.round(n);
    }
    return null;
  }

  readF9(): { field: ScaleField; weightMg?: number; rawWeightMg?: number; pieces?: number; error?: string } {
    const local = this.isLive && !!this.lastInput?.local;
    if (!this.connected && !local) return { field: this.prefs.f9Field, error: 'Scale live stream is disconnected' };
    if (!local && printing.devices.length > 0 && !this.hasOpenOnlinePort(this.lastInput?.deviceId)) {
      return { field: this.prefs.f9Field, error: 'Scale COM port is closed or offline' };
    }
    const d = this.lastInput;
    if (!d || !this.isLive) {
      return { field: this.prefs.f9Field, error: 'Scale weight is not live (no recent reading from port)' };
    }
    const pcs = this.piecesCount(d);
    if (this.prefs.f9Field === 'pieces') {
      if (pcs === null || pcs <= 0) return { field: 'pieces', error: 'Scale reading does not include pieces (pcs)' };
      return { field: 'pieces', pieces: pcs };
    }
    if (this.prefs.f9Field === 'unitWeight') {
      const uw = this.unitWeightMg(d);
      if (uw === null) return { field: 'unitWeight', error: 'Scale reading does not include unit weight' };
      return { field: 'unitWeight', weightMg: this.applyDeduction(uw), rawWeightMg: uw, pieces: pcs ?? undefined };
    }
    const raw = this.rawWeightMg(d);
    if (raw === null) return { field: 'weight', error: 'No weight value in the current scale reading' };
    return { field: 'weight', weightMg: this.applyDeduction(raw), rawWeightMg: raw, pieces: pcs ?? undefined };
  }

  acquire(onData?: (d: DeviceInput) => void): () => void {
    if (onData) this.subscribers.add(onData);
    untrack(() => {
      this.listeners++;
      if (this.listeners === 1 && hasFeature('printing') && !this.stopStream) {
        this.now = Date.now();
        this.ticker = setInterval(() => { this.now = Date.now(); }, 500);
        const stop = listenDeviceInput(
          data => {
            if (desktop?.deviceId && data.deviceId === desktop.deviceId && Date.now() - this.localAt < LIVE_TIMEOUT_MS) return;
            // What comes over the network is another computer's, whatever it says of itself: only the listener below is this one's own.
            this.feed({ ...data, local: false });
          },
          conn => {
            this.connected = conn;
            if (!conn && !this.lastInput?.local) {
              this.lastInput = null;
              this.lastReceivedAt = 0;
            }
          },
        );
        // Inside AnnexOne Desktop, this computer's own scale or scanner reads straight into the page.
        const local = (e: Event) => { this.localAt = Date.now(); this.feed({ ...(e as CustomEvent<DeviceInput>).detail, deviceId: desktop?.deviceId ?? '', local: true }); };
        // deviceId comes a moment after the page starts, so the listener goes on with call (Desktop 1.14) and reads it each time.
        if (desktop?.call) addEventListener('annexone:input', local);
        this.stopStream = () => { stop(); removeEventListener('annexone:input', local); };
        if (!printing.devices.length) {
          void getPrintingDevices()
            .then(r => { printing.devices = r.data ?? []; })
            .catch(() => {});
        }
      }
    });
    let released = false;
    return () => {
      if (released) return;
      released = true;
      if (onData) this.subscribers.delete(onData);
      this.listeners = Math.max(0, this.listeners - 1);
      if (this.listeners === 0) {
        if (this.ticker) {
          clearInterval(this.ticker);
          this.ticker = null;
        }
        if (this.stopStream) {
          this.stopStream();
          this.stopStream = null;
        }
        this.connected = false;
        this.lastInput = null;
        this.lastReceivedAt = 0;
      }
    };
  }

  // The computers and whether each one's port is open, as the API has them now (F10 asks on opening, so it never shows an old state).
  async refreshDevices() {
    try { printing.devices = (await getPrintingDevices()).data ?? []; } catch { /* the list stays as it was */ }
  }

  async setPort(device: PrintingDevice, action: 'open' | 'close') {
    this.portBusy = true;
    try {
      const livePort = device.ports?.length ? (device.portConfig?.port && device.ports.includes(device.portConfig.port) ? device.portConfig.port : device.ports[0]) : (device.portConfig?.port || '');
      const cfg = {
        ...(device.portConfig ?? {}),
        port: livePort,
        baudRate: device.portConfig?.baudRate || 9600,
        unit: device.portConfig?.unit || 'g',
      };
      const res = await controlDevicePort(device.id, action, cfg);
      toast.success(res.message || `Port ${action === 'open' ? 'opened' : 'closed'}`);
      await this.refreshDevices();
      // AnnexOne Desktop opens or closes the port a moment after the command, then tells the API what it really is (live
      // area "printing" reloads the list too); asking again then shows that, should the live stream be down.
      setTimeout(() => void this.refreshDevices(), 2000);
    } catch (e) {
      toast.error((e as Error).message || 'Could not change COM port state');
    } finally {
      this.portBusy = false;
    }
  }
}

export const scale = new ScaleController();
