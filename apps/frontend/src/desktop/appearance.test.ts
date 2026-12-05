import {describe,it,expect} from "vitest";
import {cleanDesktopAppearance} from "./DesktopAppearance";
describe("desktop appearance",()=>{it("normalizes untrusted persisted values",()=>{expect(cleanDesktopAppearance({theme:"bad",density:"bad"})).toEqual({theme:"system",density:"compact"});expect(cleanDesktopAppearance({theme:"dark",density:"touch"})).toEqual({theme:"dark",density:"touch"})})});

import {studioCommandFor,STUDIO_COMMAND_EVENT} from "./StudioShell";
it("routes commands only to the owning project",()=>{const event=new CustomEvent(STUDIO_COMMAND_EVENT,{detail:{id:"edit.undo",projectId:"p1"}});expect(studioCommandFor(event,"p1")).toBe("edit.undo");expect(studioCommandFor(event,"p2")).toBeNull();expect(studioCommandFor(new CustomEvent(STUDIO_COMMAND_EVENT,{detail:"edit.undo"}),"p1")).toBeNull()});
