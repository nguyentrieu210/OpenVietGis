import {fileURLToPath} from "node:url";
import {defineConfig,mergeConfig} from "vite";
import {sharedFrontendConfig} from "../web-next/vite.config.ts";

const dist=fileURLToPath(new URL("./dist",import.meta.url));
const local={host:"127.0.0.1",port:8080,strictPort:true};
export default defineConfig(env=>mergeConfig(sharedFrontendConfig(env,dist),{
  server:local,
  preview:local,
}));
