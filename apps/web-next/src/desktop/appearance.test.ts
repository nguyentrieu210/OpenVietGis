import {describe,it,expect} from "vitest";
import {cleanDesktopAppearance} from "./DesktopAppearance";
describe("desktop appearance",()=>{it("normalizes untrusted persisted values",()=>{expect(cleanDesktopAppearance({theme:"bad",density:"bad"})).toEqual({theme:"system",density:"compact"});expect(cleanDesktopAppearance({theme:"dark",density:"touch"})).toEqual({theme:"dark",density:"touch"})})});
