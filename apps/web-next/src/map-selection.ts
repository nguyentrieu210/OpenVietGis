export type SelectionModifier=Pick<MouseEvent,'ctrlKey'|'metaKey'|'shiftKey'|'altKey'>;
export type MapSelectionMode='replace'|'add'|'remove';
export function mapSelectionMode(e:SelectionModifier):MapSelectionMode{return e.altKey?'remove':e.ctrlKey||e.metaKey||e.shiftKey?'add':'replace'}
export function applyMapSelection(before:ReadonlySet<string>,keys:Iterable<string>,mode:MapSelectionMode){const next=new Set(mode==='replace'?[]:before);for(const key of keys){if(!key)continue;if(mode==='remove')next.delete(key);else next.add(key)}return next}
