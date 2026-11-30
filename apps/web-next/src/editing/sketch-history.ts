export type DraftHistory<T>={past:T[];present:T;future:T[]};
export const freshHistory=<T>(present:T):DraftHistory<T>=>({past:[],present,future:[]});
export function recordDraft<T>(h:DraftHistory<T>,present:T,limit=80):DraftHistory<T>{return {past:[...h.past,h.present].slice(-limit),present,future:[]}}
export function undoDraft<T>(h:DraftHistory<T>):DraftHistory<T>{return h.past.length?{past:h.past.slice(0,-1),present:h.past[h.past.length-1]!,future:[...h.future,h.present]}:h}
export function redoDraft<T>(h:DraftHistory<T>):DraftHistory<T>{return h.future.length?{past:[...h.past,h.present],present:h.future[h.future.length-1]!,future:h.future.slice(0,-1)}:h}
