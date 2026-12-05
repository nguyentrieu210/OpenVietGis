import type {LayerStyle,FeatureRow,Bookmark,ViewState} from '../platform/desktop';
import {validSymbol,type SymbolStyle} from '@openvietgis/ui-react/gis/model';
export function symbolFor(style:LayerStyle):SymbolStyle{return {color:style.color,opacity:style.opacity,size:style.size??5,stroke:style.stroke??style.color}}
export function storedSymbol(symbol:SymbolStyle):LayerStyle{if(!validSymbol(symbol))throw Error('Ký hiệu không hợp lệ');return {...symbol}}
export function attributeColumns(rows:readonly FeatureRow[]){return [...new Set(rows.flatMap(r=>Object.keys(r.attributes)))].sort((a,b)=>a.localeCompare(b,'vi')).slice(0,64)}
export function attributeText(value:unknown){if(value===null)return 'NULL';if(value===undefined)return '—';return typeof value==='string'?value:JSON.stringify(value)??'—'}
export function presentationSignature(layers:readonly {id:string;visible:boolean;style:LayerStyle;view?:Record<string,unknown>}[],active:string,bookmarks:readonly Bookmark[]=[]){return JSON.stringify([active,layers.map(l=>[l.id,l.visible,l.style.color,l.style.opacity,l.style.size??null,l.style.stroke??null,l.view??null]),bookmarks])}
// Mirrors the native project-state bounds (64 bookmarks, 120 UTF-8 bytes, no control characters).
export const MAX_BOOKMARKS=64;
export function addBookmark(list:readonly Bookmark[]|undefined,name:string,view:ViewState):Bookmark[]{
 const n=name.trim();
 if(!n||new TextEncoder().encode(n).length>120||/[\u0000-\u001f\u007f-\u009f]/.test(n))throw Error('Tên dấu trang không hợp lệ (1–120 byte, không ký tự điều khiển).');
 const rest=(list??[]).filter(b=>b.name!==n);
 if(rest.length>=MAX_BOOKMARKS)throw Error(`Tối đa ${MAX_BOOKMARKS} dấu trang mỗi dự án.`);
 return [...rest,{name:n,view:{...view}}];
}
