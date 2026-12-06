import test from 'node:test';
import assert from 'node:assert/strict';
import { classify, changedPaths } from './platform-scope.mjs';

test('web-only and Flutter-only changes are isolated', () => {
  assert.deepEqual(classify(['packages/ui-react/src/Button.tsx']), {wave0:false,desktop:false,managed:false,web:true,flutter:false});
  assert.deepEqual(classify(['packages/ui-flutter/lib/button.dart']), {wave0:false,desktop:false,managed:false,web:false,flutter:true});
});
test('all former SPEC 074 trigger paths retain their qualification', () => {
  const paths = {
    wave0: ['infra/desktop/wave0/protocol.rs','infra/desktop/tooling/Cargo.toml','specs/084-product-architecture/spec.md','.github/workflows/spec074-wave0.yml'],
    desktop: ['apps/desktop/src-tauri/main.rs','crates/ovg-project-store/Cargo.toml','crates/ovg-native-providers/Cargo.toml','apps/frontend/src/desktop/transport.ts','apps/frontend/src/main.tsx','.github/workflows/spec074-wave1.yml','infra/desktop/wave0/protocol.rs','infra/desktop/tooling/Cargo.toml'],
    managed: ['apps/desktop/managed-host/src/lib.rs','.github/workflows/spec074-wave4-managed.yml'],
    web: ['packages/ui-react/src/index.ts','packages/design-tokens/tokens.json','apps/frontend/src/App.tsx','specs/084-product-architecture/spec.md','pnpm-lock.yaml','.github/workflows/spec077-ui.yml'],
    flutter: ['packages/ui-flutter/lib/index.dart','packages/design-tokens/tokens.json','specs/084-product-architecture/spec.md','.github/workflows/spec077-ui.yml']
  };
  for (const [key, files] of Object.entries(paths)) for (const file of files) assert.equal(classify([file])[key], true, key+': '+file);
});
test('shared inputs, unknown diff and manual dispatch fail broad', () => {
  for (const files of [[], ['Cargo.lock'], ['tools/ci/platform-scope.mjs'], ['.github/workflows/ci-platform.yml']]) assert.ok(Object.values(classify(files)).every(Boolean));
  assert.deepEqual(changedPaths({EVENT:'workflow_dispatch'}), []);
  assert.deepEqual(changedPaths({EVENT:'push',BASE:'00000000',HEAD_SHA:'abc'}), []);
});
test('docs-only changes do not trigger platform builds', () => {
  assert.ok(Object.values(classify(['docs/readme.md'])).every(v=>!v));
});
test('native shared dependencies include platform consumers', () => {
  const result=classify(['crates/ovg-spatial/src/lib.rs']);
  assert.ok(result.desktop && result.flutter);
});
