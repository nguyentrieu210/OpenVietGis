import {forwardRef,useId,type ReactNode,type ComponentPropsWithoutRef,type MouseEvent as ReactMouseEvent} from 'react';
import {Button as ArcoButton,Checkbox as ArcoCheckbox,Switch as ArcoSwitch,Tabs as ArcoTabs} from './arco';
export const cx=(...values:(string|false|undefined|null)[])=>values.filter(Boolean).join(' ');
export type Variant='default'|'primary'|'danger'|'ghost';
export const Button=forwardRef<HTMLButtonElement,ComponentPropsWithoutRef<'button'>&{variant?:Variant}>(
 function Button({variant='default',type='button',className,onClick,style,disabled,...props},ref){
  return <ArcoButton {...props} ref={ref} htmlType={type} type={variant==='primary'?'primary':variant==='ghost'?'text':'default'} status={variant==='danger'?'danger':'default'} className={cx('ovg-v2-button','ovg-v2-button-'+variant,className)} {...(style!==undefined?{style}:{})} {...(disabled!==undefined?{disabled}:{})} {...(onClick?{onClick:(event:Event)=>onClick(event as unknown as ReactMouseEvent<HTMLButtonElement>)}:{})}/>;
 });
export const Input=forwardRef<HTMLInputElement,ComponentPropsWithoutRef<'input'>>(function Input({className,...props},ref){return <input ref={ref} className={cx('ovg-v2-input',className)} {...props}/>});
export const Select=forwardRef<HTMLSelectElement,ComponentPropsWithoutRef<'select'>>(function Select({className,...props},ref){return <select ref={ref} className={cx('ovg-v2-input',className)} {...props}/>});
export const Textarea=forwardRef<HTMLTextAreaElement,ComponentPropsWithoutRef<'textarea'>>(function Textarea({className,...props},ref){return <textarea ref={ref} className={cx('ovg-v2-input',className)} {...props}/>});
export function Field({label,hint,error,children}:{label:string;hint?:string;error?:string;children:(attrs:{id:string;'aria-describedby'?:string;'aria-invalid'?:true})=>ReactNode}){
 const id=useId(),hintId=id+'-hint',errorId=id+'-error';const described=[hint?hintId:'',error?errorId:''].filter(Boolean).join(' ');
 return <div className="ovg-v2-field"><label htmlFor={id}>{label}</label>{children({id,...(described?{'aria-describedby':described}:{}),...(error?{'aria-invalid':true}:{})})}{hint&&<small id={hintId}>{hint}</small>}{error&&<span id={errorId} role="alert" className="ovg-v2-error">{error}</span>}</div>;
}
export function Actions({className,...props}:ComponentPropsWithoutRef<'div'>){return <div className={cx('ovg-v2-actions',className)} {...props}/>}
export function ScrollArea({className,...props}:ComponentPropsWithoutRef<'div'>){return <div className={cx('ovg-v2-scroll',className)} {...props}/>}
export const TableScroll=forwardRef<HTMLDivElement,ComponentPropsWithoutRef<'div'>>(function TableScroll({className,...props},ref){return <div ref={ref} className={cx('ovg-v2-table-scroll',className)} {...props}/>});
export function Checkbox({label,checked,onChange,disabled}:{label:string;checked:boolean;onChange:(value:boolean)=>void;disabled?:boolean}){
 return <ArcoCheckbox className="ovg-v2-check-label" checked={checked} onChange={onChange} disabled={!!disabled}>{label}</ArcoCheckbox>;
}
export function Switch({label,checked,onChange,disabled}:{label:string;checked:boolean;onChange:(value:boolean)=>void;disabled?:boolean}){
 return <label className="ovg-v2-check-label"><ArcoSwitch aria-label={label} checked={checked} onChange={onChange} disabled={!!disabled}/>{label}</label>;
}
export function Tabs({label,items,value,onChange}:{label:string;items:readonly {id:string;label:string;content:ReactNode;disabled?:boolean}[];value:string;onChange:(value:string)=>void}){
 const keys=items.filter(i=>!i.disabled).map(i=>i.id);
 return <div aria-label={label} onKeyDown={e=>{
  if(!["ArrowLeft","ArrowRight","Home","End"].includes(e.key)||!keys.length)return;
  const current=(e.target as HTMLElement).closest('[role=tab]');if(!current)return;
  const tabs=Array.from(e.currentTarget.querySelectorAll<HTMLElement>('[role=tab]:not([aria-disabled=true])'));
  const index=tabs.indexOf(current as HTMLElement),next=e.key==="Home"?0:e.key==="End"?keys.length-1:(Math.max(0,index)+(e.key==="ArrowRight"?1:-1)+keys.length)%keys.length;
  e.preventDefault();onChange(keys[next]!);tabs[next]?.focus({preventScroll:true});
 }}><ArcoTabs activeTab={value} onChange={onChange} destroyOnHide type="card">
  {items.map(i=><ArcoTabs.TabPane key={i.id} title={i.label} disabled={!!i.disabled} className="ovg-v2-tabpanel">{i.content}</ArcoTabs.TabPane>)}
 </ArcoTabs></div>;
}

/** A controlled tab strip for existing hosts that own panel content and lifecycle. */
export function TabStrip<T extends string>({label,items,value,onChange,className,tabClassName}:{label:string;items:readonly {id:T;label:string;disabled?:boolean}[];value:T;onChange:(value:T)=>void;className?:string;tabClassName?:string}){
 const ids=items.filter(i=>!i.disabled).map(i=>i.id);
 return <div role="tablist" aria-label={label} className={cx('ovg-v2-tabs',className)}
  onKeyDown={e=>{if(!["ArrowLeft","ArrowRight","Home","End"].includes(e.key)||!ids.length)return;
   const current=(e.target as HTMLElement).closest<HTMLButtonElement>('[role=tab]');if(!current)return;
   const index=ids.indexOf(current.dataset.tabId as T),next=e.key==="Home"?ids[0]:e.key==="End"?ids.at(-1):ids[(Math.max(0,index)+(e.key==="ArrowRight"?1:-1)+ids.length)%ids.length];
   if(!next)return;e.preventDefault();onChange(next);
   const target=Array.from(e.currentTarget.querySelectorAll<HTMLButtonElement>('[role=tab]')).find(b=>b.dataset.tabId===next);target?.focus({preventScroll:true});
  }}>{items.map(i=><ArcoButton key={i.id} type="default" role="tab" data-tab-id={i.id} data-active={i.id===value?"":undefined} aria-selected={i.id===value} tabIndex={i.id===value?0:-1} disabled={!!i.disabled} className={cx('ovg-v2-tab',tabClassName,i.id===value&&'active')} onClick={()=>onChange(i.id)}>{i.label}</ArcoButton>)}</div>;
}
