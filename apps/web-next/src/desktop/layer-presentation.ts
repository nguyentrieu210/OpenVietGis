import type {LayerStyle,FeatureRow} from '../../../frontend/src/platform/desktop';
import {validSymbol,type SymbolStyle} from '@openvietgis/ui-react/gis/model';
export function symbolFor(style:LayerStyle):SymbolStyle{return {color:style.color,opacity:style.opacity,size:style.size??5,stroke:style.stroke??style.color}}
export function storedSymbol(symbol:SymbolStyle):LayerStyle{if(!validSymbol(symbol))throw Error('Ký hiệu không hợp lệ');return {...symbol}}
export function attributeColumns(rows:readonly FeatureRow[]){return [...new Set(rows.flatMap(r=>Object.keys(r.attributes)))].sort((a,b)=>a.localeCompare(b,'vi')).slice(0,64)}
export function attributeText(value:unknown){if(value===null)return 'NULL';if(value===undefined)return '—';return typeof value==='string'?value:JSON.stringify(value)??'—'}
export function presentationSignature(layers:readonly {id:string;visible:boolean;style:LayerStyle}[],active:string){return JSON.stringify([active,layers.map(l=>[l.id,l.visible,l.style.color,l.style.opacity,l.style.size??null,l.style.stroke??null])])}
