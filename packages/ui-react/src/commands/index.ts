export type CommandPlatform='web'|'desktop'|'mobile';
export type CommandContext={scope:string;locale:'vi'|'en';capabilities:ReadonlySet<string>;platform?:CommandPlatform;documentType?:string;permissions?:ReadonlySet<string>};
export type Command={id:string;labels:Record<'vi'|'en',string>;group:string;icon?:string;shortcut?:string;capability?:string;permission?:string;platforms?:readonly CommandPlatform[];documentTypes?:readonly string[];enabled?:(c:CommandContext)=>boolean;acceptsArguments?:boolean;run:(c:CommandContext,args:string)=>void|Promise<void>};
const idPattern=/^[a-z][a-z0-9_.-]{0,95}$/;
export function normalizeShortcut(s:string){const p=s.toLowerCase().split('+').map(x=>x.trim());const key=p.pop();if(!key||!/^([a-z0-9]|f[1-9]|f1[0-2]|enter|escape|space|delete|arrow(up|down|left|right))$/.test(key)||p.some(x=>!['ctrl','alt','shift','meta'].includes(x))||new Set(p).size!==p.length)throw Error('Invalid shortcut');return [...p.sort(),key].join('+')}
export class CommandRegistry{
 private commands=new Map<string,Command>();private shortcuts=new Map<string,string>();private active=new Set<string>();
 register(c:Command){if(!idPattern.test(c.id)||this.commands.has(c.id)||!c.labels.en.trim()||!c.labels.vi.trim())throw Error('Invalid command: '+c.id);const shortcut=c.shortcut?normalizeShortcut(c.shortcut):undefined;if(shortcut&&this.shortcuts.has(shortcut))throw Error('Shortcut conflict');const {shortcut:_originalShortcut,...definition}=c;this.commands.set(c.id,{...definition,labels:{...c.labels},...(shortcut?{shortcut}:{})});if(shortcut)this.shortcuts.set(shortcut,c.id);return ()=>{if(this.active.has(c.id))throw Error('Command running');this.commands.delete(c.id);if(shortcut)this.shortcuts.delete(shortcut)}}
 /** Replace the presentation's current command set atomically. Running commands
  * remain fenced until their original promise settles. */
 replaceAll(commands:readonly Command[]){
  const next=new CommandRegistry();for(const command of commands)next.register(command);
  this.commands=next.commands;this.shortcuts=next.shortcuts;
 }
 reason(id:string,c:CommandContext){
  const cmd=this.commands.get(id);
  if(!cmd)return 'unknown';
  if(cmd.platforms&&c.platform&&!cmd.platforms.includes(c.platform))return 'unsupported-platform';
  if(cmd.documentTypes?.length&&c.documentType&&!cmd.documentTypes.includes(c.documentType))return 'unsupported-document';
  if(cmd.capability&&!c.capabilities.has(cmd.capability))return 'forbidden';
  if(cmd.permission&&!c.permissions?.has(cmd.permission))return 'forbidden';
  if(this.active.has(id)||cmd.enabled?.(c)===false)return 'disabled';
  return null;
 }
 list(c:CommandContext){return [...this.commands.values()].map(x=>({id:x.id,label:x.labels[c.locale],group:x.group,...(x.shortcut!==undefined?{shortcut:x.shortcut}:{}),...(x.capability!==undefined?{capability:x.capability}:{}),...(x.permission!==undefined?{permission:x.permission}:{}),reason:this.reason(x.id,c)}))}
 async execute(id:string,context:()=>CommandContext,args=''){const c=context();if(this.reason(id,c))throw Error('Command denied');const cmd=this.commands.get(id)!;if(args.trim()&&!cmd.acceptsArguments)throw Error('Unexpected arguments');this.active.add(id);try{await cmd.run(c,args)}finally{this.active.delete(id)}}
 async keyboard(e:KeyboardEvent,context:()=>CommandContext){if(e.isComposing||e.repeat||e.defaultPrevented||(typeof Element!=='undefined'&&e.target instanceof Element&&e.target.closest('input,textarea,select,[contenteditable="true"],[role="textbox"],[aria-modal="true"]')))return false;let key:string;try{key=normalizeShortcut([e.ctrlKey?'ctrl':'',e.altKey?'alt':'',e.shiftKey?'shift':'',e.metaKey?'meta':'',e.key===' '?'space':e.key].filter(Boolean).join('+'))}catch{return false}let id=this.shortcuts.get(key);if(!id&&e.metaKey&&!e.ctrlKey)id=this.shortcuts.get(key.replace('meta','ctrl'));if(!id||this.reason(id,context()))return false;e.preventDefault();await this.execute(id,context);return true}
}
// Adapter for the existing CoreCommand registry; retain alias/argument behavior in the host.
export function coreCommandViews(registry:CommandRegistry,context:()=>CommandContext){
 return registry.list(context()).map(c=>({alias:c.id.toUpperCase(),label:c.label,group:c.group,disabled:!!c.reason,disabledReason:c.reason??undefined,run:async(args:string)=>{if(args.trim())throw Error('Unexpected arguments');await registry.execute(c.id,context)}}));
}
export {CommandPalette} from './palette';

export * from './discovery';
export * from './catalog.generated';
