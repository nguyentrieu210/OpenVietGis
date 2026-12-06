import { execFileSync } from 'node:child_process';
import { appendFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

export const scopes = ['wave0', 'desktop', 'managed', 'web', 'flutter'];
const all = () => Object.fromEntries(scopes.map(k => [k, true]));
const rules = {
  wave0: [/^infra\/desktop\/(?:wave0|tooling)\//, /^specs\/084-product-architecture\//, /^\.github\/workflows\/spec074-wave0\.yml$/],
  desktop: [/^apps\/desktop\//, /^crates\/(?:ovg-project-store|ovg-native-providers)\//, /^apps\/frontend\/src\/(?:desktop\/|main\.tsx$)/, /^infra\/desktop\/(?:wave0|tooling)\//, /^\.github\/workflows\/spec074-wave1\.yml$/, /^\.github\/workflows\/spec074-cad-sidecar\.yml$/],
  managed: [/^apps\/desktop\/managed-host\//, /^\.github\/workflows\/spec074-wave4-managed\.yml$/],
  web: [/^apps\/frontend\//, /^packages\/(?:ui-react|design-tokens|client-sdk|spatial-workspace)\//, /^specs\/084-product-architecture\//, /^pnpm-(?:lock|workspace)\.yaml$/, /^package\.json$/, /^\.github\/workflows\/spec077-ui\.yml$/],
  flutter: [/^apps\/mobile-flutter\//, /^packages\/(?:ui-flutter|design-tokens|dart-sdk|flutter-plugin-sdk)\//, /^specs\/084-product-architecture\//, /^infra\/mobile\//, /^crates\/ovg-(?:mobile|managed-mobile)/, /^\.github\/workflows\/spec077-ui\.yml$/],
};
// Shared build configuration or a changed router must exercise every platform gate.
const shared = /^(?:Cargo\.(?:toml|lock)$|rust-toolchain(?:\.toml)?$|\.cargo\/|\.github\/workflows\/ci-platform\.yml$|tools\/ci\/platform-scope)/;
export function classify(paths) {
  if (!paths.length) return all();
  const result = Object.fromEntries(scopes.map(k => [k, false]));
  for (const p of paths) {
    if (shared.test(p)) return all();
    for (const k of scopes) if (rules[k].some(r => r.test(p))) result[k] = true;
    // Shared native workspace crates can affect the desktop and mobile consumers.
    if (p.startsWith('crates/')) {
      result.desktop = true;
      result.flutter = true;
    }
    // Shared JS workspace inputs may affect the desktop web bundle.
    if (/^(?:pnpm-(?:lock|workspace)\.yaml|package\.json)$/.test(p)) result.desktop = true;
    // New packages are conservatively routed to both JS and Flutter qualification.
    if (p.startsWith('packages/') && !Object.values(rules).some(rs => rs.some(r => r.test(p)))) {
      result.web = true;
      result.desktop = true;
      result.flutter = true;
    }
  }
  return result;
}
export function changedPaths({ EVENT, BASE, HEAD_SHA }) {
  if (EVENT === 'workflow_dispatch' || !BASE || !HEAD_SHA || /^0+$/.test(BASE)) return [];
  try {
    const raw = execFileSync('git', ['diff', '--name-only', '--no-renames', '-z', BASE, HEAD_SHA], {encoding: 'utf8', maxBuffer: 16 * 1024 * 1024});
    return raw.split('\0').filter(Boolean);
  } catch (error) {
    console.error('Unable to determine changed paths; running all platform gates.', error.message);
    return [];
  }
}
if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) {
  const result = classify(changedPaths(process.env));
  const output = scopes.map(k => k + '=' + result[k]).join('\n') + '\n';
  console.log(output);
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, output);
}
