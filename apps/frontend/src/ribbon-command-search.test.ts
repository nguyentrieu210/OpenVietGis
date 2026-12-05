import {describe,it,expect} from "vitest";
import {searchRibbonCommands} from "@openvietgis/ui-react/commands/discovery";
const commands=[
 {alias:"BUFFER",label:"Vùng đệm",group:"Vector",disabled:true},
 {alias:"RASTERCLIP",label:"Cắt raster",group:"Raster",hint:"Buffer bounds"},
 {alias:"TOOLBOX",label:"Hộp công cụ",group:"Xử lý",hint:"Buffer/Clip"},
 {alias:"MODELER",label:"Mô hình",group:"Xử lý",hint:"Buffer"},
];
describe("ribbon command search",()=>{
 it("returns only exact alias even when unavailable",()=>{
  expect(searchRibbonCommands(commands,"BUFFER",{})).toEqual([commands[0]]);
  expect(searchRibbonCommands(commands,"B",{B:"BUFFER"})).toEqual([commands[0]]);
 });
 it("keeps all fuzzy matches and original category order for an empty query",()=>{
  expect(searchRibbonCommands(commands,"buff",{})).toHaveLength(4);
  expect(searchRibbonCommands(commands,"vung dem",{})).toEqual([commands[0]]);
  expect(searchRibbonCommands(commands,"",{})).toEqual(commands);
 });
});

import {executeHostCommand} from "@openvietgis/ui-react/commands/discovery";
describe("shared host command execution",()=>{
 it("preserves CAD arguments and rechecks live permissions",async()=>{
  const args:string[]=[];let current=[{alias:"LINE",label:"Vẽ đường",group:"CAD",disabled:false,run:(v:string)=>{args.push(v)}}];
  await executeHostCommand(()=>current,"line","106.6,11.1 106.7,11.2",()=>"Không có quyền");
  expect(args).toEqual(["106.6,11.1 106.7,11.2"]);
  current=[{...current[0]!,disabled:true}];
  await expect(executeHostCommand(()=>current,"LINE","1,2",()=>"Không có quyền")).rejects.toThrow("Không có quyền");
  await expect(executeHostCommand(()=>current,"LIN","",()=>"Không có quyền")).rejects.toThrow("không còn khả dụng");
  current=[current[0]!,current[0]!];
  await expect(executeHostCommand(()=>current,"LINE","",()=>"Không có quyền")).rejects.toThrow("trùng");
  expect(args).toHaveLength(1);
 });
});
import {CommandRegistry} from "@openvietgis/ui-react/commands";
import {createHostCommandBinding} from "@openvietgis/ui-react/commands/host";
describe("unified registry",()=>{
 it("isolates conflicting aliases and preserves arguments for valid commands",async()=>{
  const args:string[]=[];const run=(v:string)=>{args.push(v)};
  const registry=new CommandRegistry();
  const binding=createHostCommandBinding(registry,"project",[
   {alias:"DIST",label:"Đo",group:"GIS",run},
   {alias:"INTERSECTION",label:"Lớp",group:"GIS",run},
   {alias:"intersection",label:"Đối tượng",group:"GIS",run}
  ]);
  expect(binding.blocked.has("INTERSECTION")).toBe(true);
  expect(binding.byAlias.has("INTERSECTION")).toBe(false);
  await registry.execute(binding.ids.get("DIST")!,binding.context,"1,2 3,4");
  expect(args).toEqual(["1,2 3,4"]);
 });
 it("retains active execution fencing across command replacements",async()=>{
  const registry=new CommandRegistry(),context=()=>({scope:"project",locale:"vi" as const,capabilities:new Set<string>()});
  let finish!:()=>void;
  const command={id:"host.long",labels:{vi:"Dài",en:"Long"},group:"GIS",run:()=>new Promise<void>(r=>finish=r)};
  registry.replaceAll([command]);
  const pending=registry.execute(command.id,context);
  registry.replaceAll([command]);
  await expect(registry.execute(command.id,context)).rejects.toThrow("denied");
  finish();await pending;
  expect(registry.reason(command.id,context())).toBe(null);
 });
});
