import {defineConfig} from "vite";
import {fileURLToPath} from "node:url";
import {sharedFrontendConfig} from "../web-next/vite.config";
const root=fileURLToPath(new URL(".",import.meta.url));
export default defineConfig(env=>({...sharedFrontendConfig(env,fileURLToPath(new URL("./dist",import.meta.url))),root,base:"/"}));
