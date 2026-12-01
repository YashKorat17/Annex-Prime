import { untrack } from 'svelte';
import { toast } from 'svelte-sonner';
import { controlDevicePort, getPrintingDevices, listenDeviceInput } from './api';
import { printing } from './printready.svelte';
import { hasFeature, type DeviceInput, type PrintingDevice } from './types';

export type ScaleField = 'weight' | 'pieces' | 'unitWeight';

export interface ScalePrefs {
  f9Field: ScaleField;
  deductionG: number;
}

const STORAGE_KEY = 'annexprime:scale-settings';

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
  connected = $state(false);
  portBusy = $state(false);

  private listeners = 0;
  private stopStream: (() => void) | null = null;
  private subscribers = new Set<(d: DeviceInput) => void>();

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

  rawWeightMg(d: DeviceInput | null = this.lastInput): number | null {
    if (!d) return null;
    const fromVal = d.values?.find(v => v.field === 'weight');
    if (fromVal) {
      const n = numFrom(fromVal);
      if (n !== null) return unitToMg(n, fromVal.unit || d.unit);
    }
    if ((d.unit || '').toLowerCase() === 'pcs') return null;
    const n = numFrom(d);
    return n !== null ? unitToMg(n, d.unit) : null;
  }

  deductedWeightMg(d: DeviceInput | null = this.lastInput): number | null {
    const raw = this.rawWeightMg(d);
    return raw === null ? null : this.applyDeduction(raw);
  }

  unitWeightMg(d: DeviceInput | null = this.lastInput): number | null {
    if (!d?.values?.length) return null;
    const u = d.values.find(v => v.field === 'unitWeight');
    if (!u) return null;
    const n = numFrom(u);
    return n !== null ? unitToMg(n, u.unit || d.unit) : null;
  }

  piecesCount(d: DeviceInput | null = this.lastInput): number | null {
    if (!d) return null;
    const p = d.values?.find(v => v.field === 'pieces');
    if (p) {
      const n = numFrom(p);
      if (n !== null && n >= 0) return Math.round(n);
    }
    if ((d.unit || '').toLowerCase() === 'pcs') {
      const n = numFrom(d);
      if (n !== null && n >= 0) return Math.round(n);
    }
    return null;
  }

  readF9(): { field: ScaleField; weightMg?: number; rawWeightMg?: number; pieces?: number; error?: string } {
    const d = this.lastInput;
    if (!d) return { field: this.prefs.f9Field, error: 'No reading received from the scale port yet' };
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
        this.stopStream = listenDeviceInput(
          data => {
            this.lastInput = data;
            for (const cb of this.subscribers) cb(data);
          },
          conn => {
            this.connected = conn;
          },
        );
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
      if (this.listeners === 0 && this.stopStream) {
        this.stopStream();
        this.stopStream = null;
        this.connected = false;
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
