import {it,expect} from "vitest";
import {readFileSync} from "node:fs";
import {parseExpression,evaluateExpression,type ExpressionValue} from "./label-expr";
type Case={expr:string;fields?:string[];attrs?:Record<string,unknown>;geometry?:Record<string,number>;now?:string;result?:ExpressionValue;error?:boolean;parse_error?:boolean};
const {cases}=JSON.parse(new TextDecoder().decode(readFileSync(new URL("../../../../contracts/expressions/cases.json",import.meta.url)))) as {cases:Case[]};
it("matches the shared SPEC 092 expression vectors used by the Rust server",()=>{
 expect(cases.length).toBeGreaterThan(50);
 for(const c of cases){
  if(c.parse_error){expect(()=>parseExpression(c.expr,c.fields),c.expr).toThrow();continue}
  const ast=parseExpression(c.expr,c.fields),run=()=>evaluateExpression(ast,c.attrs??{},{...(c.geometry?{geometry:c.geometry}:{}),...(c.now?{now:c.now}:{})});
  if(c.error)expect(run,c.expr).toThrow();
  else if(typeof c.result==="number")expect(run(),c.expr).toBeCloseTo(c.result,12);
  else expect(run(),c.expr).toEqual(c.result);
 }
});
