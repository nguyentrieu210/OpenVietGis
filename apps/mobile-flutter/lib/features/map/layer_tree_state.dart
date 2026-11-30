/// Presentation-only layer operations. Never mutate project geometry or revision.
Set<String>? showLayerGroup(Set<String> visible, Iterable<String> members,{int limit=8}){
 final next={...visible,...members};
 return next.length<=limit?next:null;
}
Set<String> hideLayerGroup(Set<String> visible, Iterable<String> members,String active){
 final ids=members.toSet();
 return visible.where((id)=>id==active||!ids.contains(id)).toSet();
}
void reorderLayer(List<String> order,int from,int to){
 if(from<0||from>=order.length||to<0||to>order.length)throw RangeError('Invalid layer position');
 if(to>from)to--;
 final id=order.removeAt(from);
 order.insert(to,id);
}
