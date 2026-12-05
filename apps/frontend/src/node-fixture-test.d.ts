// Narrow Node APIs for fixture tests, not browser code.
// Keep Node globals out of the browser application type environment.
declare module "node:fs" {
  export function readFileSync(path: URL): Uint8Array;
  export function writeFileSync(path: string, data: Uint8Array): void;
}

declare module "node:process" {
  export const env: Record<string,string|undefined>;
}
