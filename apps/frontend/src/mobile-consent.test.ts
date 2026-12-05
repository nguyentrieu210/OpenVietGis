import {describe,it,expect} from "vitest";
import {parseMobileConsent,mobileCallback} from "./mobile-consent";
const origin="https://gis.example.invalid";
const query=new URLSearchParams({client_id:"openvietgis-mobile",code_challenge:"a".repeat(43),code_challenge_method:"S256",state:"b".repeat(43),device_id:"12345678-1234-1234-1234-123456789abc"}).toString();
describe("mobile consent candidate",()=>{
 it("accepts exact PKCE parameters and returns fragment only",()=>{
  const req=parseMobileConsent(query);
  const u=new URL(mobileCallback(origin,req,{iss:origin,code:"one-use",expires_in:300}));
  expect(u.pathname).toBe("/mobile/callback");
  expect(u.search).toBe("");
  expect(new URLSearchParams(u.hash.slice(1)).get("state")).toBe(req.state);
 });
 it("rejects injected destination, duplicates and wrong issuer",()=>{
  expect(()=>parseMobileConsent(query+"&redirect_uri=https://evil.invalid")).toThrow();
  expect(()=>parseMobileConsent(query+"&state=duplicate")).toThrow();
  expect(()=>mobileCallback(origin,parseMobileConsent(query),{iss:"https://evil.invalid",code:"one-use",expires_in:300})).toThrow();
 });
});
