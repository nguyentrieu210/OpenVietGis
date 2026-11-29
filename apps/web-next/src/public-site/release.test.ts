import {describe,it,expect} from "vitest";
import {content,selectReleases,validRelease} from "./release";
const now=Date.parse("2026-11-30T00:00:00Z");
describe("public release metadata",()=>{
 it("never promotes preview to stable",()=>expect(selectReleases("windows","x64","stable",now)).toEqual([]));
 it("lists only correct OS, architecture and channel",()=>{expect(selectReleases("windows","x64","preview",now)).toHaveLength(1);expect(selectReleases("linux","ARM64","preview",now)).toEqual([]);expect(selectReleases("ios","ARM64","preview",now)).toEqual([])});
 it("rejects expired, future, malformed, non-repository URL or unqualified stable",()=>{const r=content.releases[0]!;expect(validRelease(r,now)).toBe(true);expect(validRelease(r,Date.parse("2027-03-01"))).toBe(false);expect(validRelease({...r,source_sha:"bad"},now)).toBe(false);expect(validRelease({...r,download_url:"https://evil.example"},now)).toBe(false);expect(validRelease({...r,channel:"stable"},now)).toBe(false);expect(validRelease({...r,published_at:"2027-01-01"},now)).toBe(false)});
});
