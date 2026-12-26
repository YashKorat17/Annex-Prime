// occt-import-js (STEP, IGES and BREP files) comes without types: what cadworker.ts uses of it.
declare module 'occt-import-js' {
 export default function occt(options?: { wasmBinary?: ArrayBuffer }): Promise<{ ReadFile(kind: string, data: Uint8Array, params: object): { success: boolean; meshes?: { attributes: { position: { array: number[] } }; index: { array: number[] } }[] } }>;
}
