import {defineConfig} from "@playwright/test";
import {readFixture} from "./tests/offline-server/fixture";

const fixture=readFixture();
// External, dedicated Axum + PostGIS + built Web services are provisioned by the
// operator. Deliberately no fallback to fixtures, the legacy Python API or live.
export default defineConfig({
  testDir:"./tests/offline-server",
  testMatch:"**/*.spec.ts",
  workers:1,
  retries:0,
  timeout:300_000,
  expect:{timeout:15_000},
  captureGitInfo:{commit:true,diff:false},
  outputDir:"dist/offline-server-results",
  reporter:[["list"],["json",{outputFile:"dist/offline-server-results/results.json"}]],
  use:{
    baseURL:fixture.web_base_url,viewport:{width:1280,height:900},
    serviceWorkers:"allow",trace:"off",video:"off",screenshot:"off",
    actionTimeout:15_000,navigationTimeout:30_000
  }
});
