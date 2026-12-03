import {useEffect,useId,useRef,useState} from 'react';
import {Button,Input,Modal} from '../arco';
import {IconSearch} from '../arco-icons';
import {searchCommands,type SearchableCommand} from './discovery';
import './palette.css';

const words={
 vi:{title:'Tìm công cụ và lệnh',search:'Tìm lệnh Workbench',placeholder:'Tên công cụ, mã lệnh hoặc nhóm…',results:'Kết quả tìm lệnh',empty:'Không tìm thấy lệnh.',help:'lệnh · ↑ ↓ chọn · Enter thực thi · Esc đóng',denied:'Không thể thực hiện lệnh.'},
 en:{title:'Commands',search:'Search commands',placeholder:'Search tools, names or groups…',results:'Search results',empty:'No matching commands.',help:'commands · ↑ ↓ select · Enter run · Esc close',denied:'Unable to run this command.'}
};
type PaletteProps<T extends SearchableCommand>={
 commands:readonly T[];aliases?:Readonly<Record<string,string>>;locale:keyof typeof words;
 open:boolean;onClose:()=>void;afterClose?:()=>void;onChoose:(command:T)=>void;
 disabledReason:(command:T)=>string;busy?:boolean;error?:string;contentId?:string;
};
const noAliases={};

export function CommandPaletteView<T extends SearchableCommand>({
 commands,aliases=noAliases,locale,open,onClose,afterClose,onChoose,disabledReason,busy=false,error,contentId
}:PaletteProps<T>){
 const copy=words[locale],listId=useId();
 const [query,setQuery]=useState(''),[index,setIndex]=useState(0);
 const inputHost=useRef<HTMLDivElement>(null);
 const items=open?searchCommands(commands,query,aliases,100):[];
 const selected=Math.min(index,items.length-1);
 const choose=(item:T|undefined)=>{if(item&&!busy&&!item.disabled)onChoose(item)};
 useEffect(()=>{
  if(!open)return;
  setQuery('');setIndex(0);
  inputHost.current?.querySelector('input')?.focus();
 },[open]);
 useEffect(()=>{
  if(open&&selected>=0)document.getElementById(listId+'-'+selected)?.scrollIntoView({block:'nearest'});
 },[open,selected,listId]);
 return <Modal className="ovg-command-palette" title={copy.title} visible={open} footer={null}
   onCancel={onClose} {...(afterClose?{afterClose}:{})} unmountOnExit focusLock escToExit={open}
   {...(open?{}:{wrapStyle:{pointerEvents:'none'},maskStyle:{pointerEvents:'none'}})}
   style={{width:600,maxWidth:'calc(100vw - 24px)'}}>
  <div className="ovg-command-palette-search" id={contentId} ref={inputHost}><Input
    aria-label={copy.search} role="combobox" aria-expanded={open} aria-autocomplete="list" aria-controls={listId}
    aria-activedescendant={selected>=0?listId+'-'+selected:undefined}
    prefix={<IconSearch/>} allowClear value={query} placeholder={copy.placeholder}
    onChange={value=>{setQuery(value);setIndex(0)}} onKeyDown={event=>{
     if(event.nativeEvent.isComposing)return;
     if(event.key==='Enter'){event.preventDefault();choose(items[selected]);return}
     if(items.length&&(event.key==='ArrowDown'||event.key==='ArrowUp')){
      event.preventDefault();setIndex((selected+items.length+(event.key==='ArrowDown'?1:-1))%items.length);
     }
    }}/></div>
  <div id={listId} className="ovg-palette-results" role="listbox" aria-label={copy.results} aria-busy={busy}>
   {items.map((item,i)=><Button key={item.alias} id={listId+'-'+i} type="text" role="option"
     tabIndex={-1} aria-selected={i===selected} data-active={i===selected} className="ovg-palette-result"
     disabled={busy||item.disabled===true} onClick={()=>choose(item)}>
    <code>{item.alias}</code><span>{item.label}<small>{[item.group,item.shortcut,item.disabled?disabledReason(item):item.hint].filter(Boolean).join(' · ')}</small></span>
   </Button>)}
   {!items.length&&<p>{copy.empty}</p>}
  </div>
  {error&&<p role="alert">{error}</p>}
  <div className="ovg-palette-foot">{items.length} {copy.help}</div>
 </Modal>;
}
