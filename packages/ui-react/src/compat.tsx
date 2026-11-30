import React,{type ButtonHTMLAttributes,type InputHTMLAttributes,type HTMLAttributes,type SelectHTMLAttributes,type TextareaHTMLAttributes} from "react";
import {Button as SharedButton,Input as SharedInput,Select as SharedSelect,Textarea as SharedTextarea,Actions as SharedActions,TableScroll as SharedTableScroll,ScrollArea as SharedScrollArea,TabStrip,cx} from './primitives';
/** Compatibility adapters preserve legacy DOM hooks, not a second implementation. */
export function Button({className="",variant="default",...props}:ButtonHTMLAttributes<HTMLButtonElement>&{variant?:"default"|"primary"|"danger"}){
 return <SharedButton variant={variant} className={cx('ovg-ui-button','ovg:min-w-0',variant!=="default"&&variant,className)} {...props}/>;
}
export function Input({className="",...props}:InputHTMLAttributes<HTMLInputElement>){return <SharedInput className={cx('ovg-ui-input','ovg:min-w-0','ovg:max-w-full',className)} {...props}/>;}
export function Select({className="",...props}:SelectHTMLAttributes<HTMLSelectElement>){return <SharedSelect className={cx('ovg-ui-input','ovg:min-w-0','ovg:max-w-full',className)} {...props}/>;}
export function Textarea({className="",...props}:TextareaHTMLAttributes<HTMLTextAreaElement>){return <SharedTextarea className={cx('ovg-ui-input','ovg:min-w-0','ovg:max-w-full',className)} {...props}/>;}
export function Actions({className="",...props}:HTMLAttributes<HTMLDivElement>){return <SharedActions className={cx('ovg-ui-actions','ovg:min-w-0',className)} {...props}/>;}
export const TableScroll=React.forwardRef<HTMLDivElement,HTMLAttributes<HTMLDivElement>>(function TableScroll({className="",...props},ref){return <SharedTableScroll ref={ref} className={cx('ovg-ui-table-scroll',className)} {...props}/>;});
export const TableScrollRef=TableScroll;
export function ScrollArea({className="",...props}:HTMLAttributes<HTMLDivElement>){return <SharedScrollArea className={cx('ovg-ui-scroll',className)} {...props}/>;}
export function Tabs<T extends string>({tabs,tab,set,className="",label="Phân hệ"}:{tabs:readonly (readonly [T,string])[];tab:T;set:(v:T)=>void;className?:string;label?:string}){
 return <TabStrip label={label} items={tabs.map(([id,label])=>({id,label}))} value={tab} onChange={set} className={cx('ovg-ui-tabs',className)} tabClassName="ovg-ui-button"/>;
}
// Existing implicit-label form contract remains valid for native inputs.
export function Field({label,children,className="",...props}:React.LabelHTMLAttributes<HTMLLabelElement>&{label:React.ReactNode}){return <label {...props} className={cx('ovg-v2-field','ovg-ui-field',className)}><span>{label}</span>{children}</label>;}
