import type {ProcessingAlgorithm,ProcessingJob,SpatialCrsRegistry,SpatialLayer} from "@openvietgis/client-sdk";
export type Algorithm=ProcessingAlgorithm["id"];
export type ProcessingSourcePin={source_id:string;content_revision:string;schema_revision:string};
export type ProcessingRequest={algorithm_id:Algorithm;input_layer_id:string;overlay_layer_id:string|null;parameters:Record<string,unknown>;output_name:string;operation_id:string;expected_input?:ProcessingSourcePin;expected_overlay?:ProcessingSourcePin};
/** A registry parameter: a number (min–max), a field id or text (min–max characters) or a fixed choice. */
export type ToolParam={key:string;label:string;nullable?:boolean}&({kind?:undefined;integer?:boolean;min:number;max:number;default?:number}|{kind:"field"|"numeric_field"|"text";min:number;max:number;default?:undefined}|{kind:"choice";choices:readonly (readonly [string,string])[];default:string});
export type AnalysisTool={label:string;alias:string;about:string;input:readonly string[];overlay?:readonly string[]|"same";params:readonly ToolParam[]};
const ANY=["Point","LineString","Polygon"],SHAPES=["LineString","Polygon"];
const crsLength=(key:string,label:string):ToolParam=>({key,label:label+" (đơn vị CRS của lớp)",min:1e-6,max:1e6});
const field=(kind:"field"|"numeric_field"):ToolParam=>({key:"field",label:kind==="field"?"Trường":"Trường số",kind,min:1,max:128});
/** SPEC 089 tools: mirror of the shared registry rules (families, parameter bounds); the server re-validates. */
export const ANALYSIS_TOOLS={
 symmetric_difference:{label:"Hiệu đối xứng",alias:"SYMDIFF",about:"Giữ phần chỉ thuộc một trong hai lớp polygon; ghi ID nguồn hai phía.",input:["Polygon"],overlay:["Polygon"],params:[]},
 merge_layers:{label:"Gộp lớp",alias:"MERGELAYERS",about:"Nối hai lớp cùng kiểu hình học thành một lớp; giữ ID và thuộc tính hai phía.",input:ANY,overlay:"same",params:[]},
 centroids:{label:"Trọng tâm",alias:"CENTROIDS",about:"Một điểm trọng tâm cho mỗi đối tượng; giữ ID và thuộc tính.",input:ANY,params:[]},
 convex_hull:{label:"Bao lồi",alias:"CONVEXHULL",about:"Bao lồi từng đối tượng tuyến/vùng; bỏ đối tượng thẳng hàng không có diện tích.",input:SHAPES,params:[]},
 simplify:{label:"Đơn giản hóa",alias:"SIMPLIFYLAYER",about:"Douglas-Peucker theo dung sai; giữ nguyên đối tượng nếu kết quả không hợp lệ.",input:SHAPES,params:[crsLength("tolerance","Dung sai")]},
 smooth:{label:"Làm trơn",alias:"SMOOTH",about:"Làm trơn Chaikin; tuyến giữ hai đầu mút, giữ nguyên đối tượng nếu kết quả không hợp lệ.",input:SHAPES,params:[{key:"iterations",label:"Số lần lặp",integer:true,min:1,max:5,default:1}]},
 densify:{label:"Chèn đỉnh",alias:"DENSIFY",about:"Chia đều mọi đoạn dài hơn ngưỡng; tối đa 4096 đỉnh mỗi đối tượng.",input:SHAPES,params:[crsLength("max_segment_length","Độ dài đoạn tối đa")]},
 line_intersections:{label:"Giao điểm tuyến",alias:"LINEINTERSECT",about:"Điểm cắt giữa từng cặp tuyến của hai lớp; bỏ đoạn chồng thẳng hàng.",input:["LineString"],overlay:["LineString"],params:[]},
 count_points_in_polygon:{label:"Đếm điểm trong vùng",alias:"COUNTPOINTS",about:"Đếm điểm nằm trong hoặc trên biên mỗi vùng.",input:["Polygon"],overlay:["Point"],params:[]},
 nearest_neighbour:{label:"Đối tượng gần nhất",alias:"NEARESTJOIN",about:"Nối mỗi đối tượng với đối tượng gần nhất của lớp kia (khoảng cách phẳng theo CRS); trùng khoảng cách chọn ID nhỏ.",input:ANY,overlay:ANY,params:[]},
 points_along_lines:{label:"Điểm dọc tuyến",alias:"POINTSALONG",about:"Đặt điểm cách đều từ đầu tuyến; tối đa 4096 điểm mỗi tuyến.",input:["LineString"],params:[crsLength("distance","Khoảng cách")]},
 locate_points_on_lines:{label:"Định vị điểm trên tuyến",alias:"LOCATEALONG",about:"Tìm tuyến gần nhất cho mỗi điểm; ghi lý trình (measure) và khoảng lệch.",input:["Point"],overlay:["LineString"],params:[]},
 dbscan:{label:"Cụm DBSCAN",alias:"DBSCAN",about:"Gom cụm điểm theo mật độ; điểm nhiễu không có mã cụm. Mã cụm đánh theo ID nhỏ nhất.",input:["Point"],params:[crsLength("eps","Bán kính"),{key:"min_points",label:"Số điểm tối thiểu",integer:true,min:1,max:1000,default:5}]},
 kmeans:{label:"Cụm K-means",alias:"KMEANS",about:"Chia điểm thành k cụm; k lớn hơn số điểm thì giảm về số điểm.",input:["Point"],params:[{key:"clusters",label:"Số cụm k",integer:true,min:1,max:100,default:5}]},
 voronoi:{label:"Đa giác Voronoi",alias:"VORONOI",about:"Mỗi điểm một ô Voronoi, cắt theo khung bao nới thêm % cạnh dài; điểm trùng vị trí dùng chung ô. Tối đa 5000 điểm.",input:["Point"],params:[{key:"buffer_percent",label:"Nới khung bao (%)",min:0,max:100,default:0}]},
 delaunay:{label:"Tam giác Delaunay",alias:"DELAUNAY",about:"Lưới tam giác Delaunay từ các điểm; ghi ID ba đỉnh (điểm trùng vị trí lấy ID nhỏ nhất). Tối đa 5000 điểm.",input:["Point"],params:[]},
 distance_matrix:{label:"Ma trận khoảng cách",alias:"DISTMATRIX",about:"Mỗi điểm nguồn nối với tối đa k điểm đích gần nhất; khoảng cách phẳng theo CRS, trùng khoảng cách chọn ID nhỏ.",input:["Point"],overlay:["Point"],params:[{key:"max_targets",label:"Số điểm đích tối đa k",integer:true,min:1,max:1000,default:1000}]},
 hotspot:{label:"Điểm nóng Getis-Ord Gi*",alias:"HOTSPOT",about:"Chỉ số Gi* (z, p) của một trường số; trọng số nhị phân theo dải khoảng cách hoặc k láng giềng, tính cả chính đối tượng. Tối đa 5000 đối tượng.",input:ANY,params:[field("numeric_field"),{key:"weights",label:"Trọng số",kind:"choice",choices:[["distance_band","Dải khoảng cách"],["k_nearest","k láng giềng gần nhất"]],default:"distance_band"},{...crsLength("distance","Khoảng cách dải, bắt buộc với dải khoảng cách"),nullable:true},{key:"neighbours",label:"Số láng giềng k",integer:true,min:1,max:100,default:8}]},
 kde_heatmap:{label:"Bản đồ nhiệt KDE",alias:"HEATMAP",about:"Mật độ hạt nhân quartic trên lưới ô vuông (tối đa 4096 ô); bỏ ô mật độ 0. Tối đa 5000 điểm.",input:["Point"],params:[crsLength("radius","Bán kính"),crsLength("cell_size","Cạnh ô lưới")]},
 idw:{label:"Nội suy IDW",alias:"IDW",about:"Nội suy nghịch đảo khoảng cách từ một trường số lên lưới ô (tối đa 4096 ô, 2–5000 điểm).",input:["Point"],params:[field("numeric_field"),crsLength("cell_size","Cạnh ô lưới"),{key:"power",label:"Số mũ",min:.5,max:4,default:2}]},
 kriging:{label:"Nội suy Kriging",alias:"KRIGING",about:"Kriging thường với variogram mũ; ghi giá trị và phương sai mỗi ô (6–256 điểm, tối đa 4096 ô).",input:["Point"],params:[field("numeric_field"),crsLength("cell_size","Cạnh ô lưới")]},
 split_by_attribute:{label:"Tách lớp theo thuộc tính",alias:"SPLITLAYER",about:"Giữ đối tượng có trường bằng đúng giá trị nhập; mỗi giá trị một lớp kết quả, thêm từng giá trị vào batch để tách thành nhiều lớp.",input:ANY,params:[field("field"),{key:"value",label:"Giá trị",kind:"text",min:0,max:4096}]},
 topology_check:{label:"Kiểm tra topology",alias:"TOPOCHECK",about:"Lớp điểm lỗi: hình học không hợp lệ, vùng chồng lấn, khe hở giữa các vùng và đầu tuyến treo. Tối đa 5000 đối tượng.",input:ANY,params:[]},
} as const satisfies Record<string,AnalysisTool>;
export type AnalysisAlgorithm=keyof typeof ANALYSIS_TOOLS;
/** Typed [id, tool] pairs in registry order, for menus and tables. */
export const analysisToolList=Object.entries(ANALYSIS_TOOLS as Readonly<Record<AnalysisAlgorithm,AnalysisTool>>) as [AnalysisAlgorithm,AnalysisTool][];
export const analysisTool=(id:unknown):AnalysisTool|undefined=>typeof id==="string"&&Object.hasOwn(ANALYSIS_TOOLS,id)?ANALYSIS_TOOLS[id as AnalysisAlgorithm]:undefined;
export const supportedAlgorithm=(id:unknown):id is Algorithm=>id==="buffer"||id==="clip"||id==="dissolve"||id==="difference"||id==="intersection"||id==="union"||id==="reproject"||id==="spatial_join"||!!analysisTool(id);
/** Geometry family rule for an input (and overlay) family; the eight R008 tools keep their own checks. */
export function analysisFamiliesOk(algo:Algorithm,input:string|undefined,overlay?:string):boolean{
 const tool=analysisTool(algo);if(!tool)return true;
 if(!input||!tool.input.includes(input))return false;
 if(!tool.overlay||overlay===undefined)return true;
 return tool.overlay==="same"?overlay===input:tool.overlay.includes(overlay);
}
/** Exact SPEC 089/095 parameters (defaults applied, absent nullables omitted) or null; rejects unknown keys and coerced values like the registry. */
export function analysisParameters(algo:Algorithm,raw:Record<string,unknown>):Record<string,number|string>|null{
 const tool=analysisTool(algo);if(!tool||Object.keys(raw).some(k=>!tool.params.some(p=>p.key===k)))return null;
 const out:Record<string,number|string>={};
 for(const p of tool.params){
  const v=raw[p.key]??p.default;if(v==null&&p.nullable)continue;
  const ok=p.kind==="choice"?p.choices.some(([c])=>c===v):p.kind===undefined?typeof v==="number"&&Number.isFinite(v)&&(!p.integer||Number.isInteger(v))&&v>=p.min&&v<=p.max:typeof v==="string"&&Array.from(v).length>=p.min&&Array.from(v).length<=p.max;
  if(!ok)return null;out[p.key]=v as number|string;
 }
 return algo==="hotspot"&&out.weights==="distance_band"&&out.distance===undefined?null:out;
}
/** "Label: allowed values", for validation messages. */
export const paramHint=(p:ToolParam)=>p.label+": "+(p.kind==="choice"?p.choices.map(c=>c[1]).join(" / "):p.kind===undefined?p.min+"–"+p.max+(p.integer?" (số nguyên)":""):p.kind==="text"?"tối đa "+p.max+" ký tự":"chọn trường"+(p.kind==="numeric_field"?" số":"")+" của lớp đầu vào");
export const NATIVE_VN2000_CRSS=[4756,3405,3406,5896,5897,5898,5899,9205,9206,9207,9208,9209,9210,9211,9212,9213,9214,9215,9216,9217,9218] as const;
export const REPROJECT_CRSS=[4326,3857,...NATIVE_VN2000_CRSS] as const;
export const extendedNativeCrs=(code:number|undefined)=>code!==4756&&code!==5899&&NATIVE_VN2000_CRSS.some(c=>c===code);
export function reprojectTargets(native:number|undefined):number[]{
 if(native===4326)return [4326,3857,4756,5899];if(native===3857)return [4326,3857];if(native===4756||native===5899)return [4326,...NATIVE_VN2000_CRSS.filter(c=>c!==native)];if(NATIVE_VN2000_CRSS.some(c=>c===native))return [4326,...NATIVE_VN2000_CRSS.filter(c=>c!==native)];return [];
}
/** Reproject target label: the registry's CRS name and, when the server lists an approved direct edge, its method and tolerance. */
export function crsTargetLabel(code:number,source:number|undefined,registry?:SpatialCrsRegistry){
 const name=registry?.profiles.find(p=>p.code===code)?.name,edge=registry?.transformations.find(t=>t.source_code===source&&t.target_code===code);
 const note=edge?" · "+edge.method+" ±"+edge.tolerance+(edge.tolerance_unit==="metre"?" m":"°"):code===4326&&source!==3857&&source!==4326?" · cần kiểm chứng datum":code!==4326&&code!==3857&&code!==4756&&code!==5899?" · phép chiếu gốc":"";
 return "EPSG:"+code+(name?" "+name:"")+note;
}
export const overlayAlgorithm=(id:Algorithm)=>id==="clip"||id==="difference"||id==="intersection"||id==="union"||id==="spatial_join"||!!analysisTool(id)?.overlay;
export const processingLayer=(l:SpatialLayer)=>l.lifecycle==="active"&&l.source.lifecycle==="active"&&l.source.validation_state==="ready"&&!!l.source.stored_crs?.code&&l.source.feature_count!=null&&l.capabilities.some(c=>c.name==="feature_read"&&c.available&&c.actor_authorized);
const revision=(v:unknown):v is string=>typeof v==="string"&&/^[a-f0-9]{64}$/.test(v);
export function sourcePin(l:SpatialLayer):ProcessingSourcePin{
 if(!l.source_id||!revision(l.source.content_revision)||!revision(l.source.schema_revision))throw Error("Thiếu phiên bản nguồn; tải lại danh mục.");
 return {source_id:l.source_id,content_revision:l.source.content_revision,schema_revision:l.source.schema_revision};
}
function readPin(raw:unknown):ProcessingSourcePin|null{
 if(!raw||typeof raw!=="object")return null;
 const p=raw as ProcessingSourcePin;
 return typeof p.source_id==="string"&&!!p.source_id&&revision(p.content_revision)&&revision(p.schema_revision)?{source_id:p.source_id,content_revision:p.content_revision,schema_revision:p.schema_revision}:null;
}
export function processingRequest(algo:Algorithm,layer:SpatialLayer|undefined,overlay:SpatialLayer|undefined,distance:string,segments:string,group:string,name:string,operation:string,options:{targetSrid?:number;predicate?:string;joinType?:string;matchMode?:string;values?:Record<string,string>}={}):ProcessingRequest{
 if(!layer||!processingLayer(layer))throw Error("Chọn lớp đầu vào đang hoạt động và dữ liệu sẵn sàng.");
 if(algo!=="reproject"&&(extendedNativeCrs(layer.source.stored_crs?.code)||extendedNativeCrs(overlay?.source.stored_crs?.code)))throw Error("Lớp VN-2000 mở rộng hiện chỉ hỗ trợ Reproject.");
 if(!name.trim()||Array.from(name.trim()).length>200)throw Error("Tên lớp kết quả phải có 1–200 ký tự.");
 let parameters:Record<string,unknown>={};
 const tool=analysisTool(algo);
 if(overlayAlgorithm(algo)&&(!overlay||!processingLayer(overlay)||overlay.id===layer.id||overlay.source_id===layer.source_id||(!tool&&algo!=="spatial_join"&&overlay.source.schema.geometry_family!=="Polygon")))throw Error(tool?"Chọn lớp phủ có nguồn khác đầu vào.":"Chọn lớp phủ Polygon có nguồn khác đầu vào.");
 if(tool){
  if(!analysisFamiliesOk(algo,layer.source.schema.geometry_family,overlay?.source.schema.geometry_family))throw Error(tool.label+" cần đầu vào "+tool.input.join("/")+(tool.overlay?" và lớp phủ "+(tool.overlay==="same"?"cùng kiểu":tool.overlay.join("/")):"")+".");
  // Text values are matched exactly, so only numbers and field ids are trimmed.
  const raw=Object.fromEntries(tool.params.flatMap(p=>{const s=options.values?.[p.key]??"",v=p.kind==="text"?s:s.trim();return v?[[p.key,p.kind===undefined?Number(v):v] as const]:[]}));
  const checked=analysisParameters(algo,raw);
  if(!checked)throw Error(tool.params.map(paramHint).join("; ")+".");
  for(const p of tool.params)if(p.kind==="field"||p.kind==="numeric_field"){const f=layer.source.schema.fields.find(x=>x.field_id===checked[p.key]);if(!f||p.kind==="numeric_field"&&f.type!=="integer"&&f.type!=="decimal")throw Error(paramHint(p)+".")}
  parameters=checked;
 }
 if(algo==="union"&&layer.source.schema.geometry_family!=="Polygon")throw Error("Union cần hai lớp Polygon.");
 if(algo==="reproject"){
  if(!reprojectTargets(layer.source.stored_crs?.code).includes(options.targetSrid??0))throw Error("Chọn cặp CRS có phép chuyển đổi được duyệt. Đổi datum cần dữ liệu kiểm chứng; đổi phép chiếu trong cùng datum phải nằm trong vùng EPSG.");
  parameters={target_srid:options.targetSrid};
 }
 if(algo==="spatial_join"){
  const predicate=options.predicate??"intersects",join_type=options.joinType??"left",match_mode=options.matchMode??"all";
  if(!["intersects","within","contains","touches","overlaps","crosses","equals"].includes(predicate)||!["left","inner"].includes(join_type)||!["all","first"].includes(match_mode))throw Error("Tham số nối không gian không hợp lệ.");
  parameters={predicate,join_type,match_mode};
 }
 if(algo==="buffer"){
  const d=Number(distance),s=Number(segments);
  if(!distance.trim()||!Number.isFinite(d)||d<.1||d>500000||!/^\d+$/.test(segments)||s<2||s>16)throw Error("Khoảng cách 0,1–500.000 m; số đoạn nguyên 2–16.");
  parameters={distance_meters:d,quad_segs:s};
 }
 if(algo==="dissolve"){
  if(group&&!layer.source.schema.fields.some(f=>f.field_id===group))throw Error("Trường gom nhóm không thuộc schema đầu vào.");
  parameters={group_by_field:group||null};
 }
 return {algorithm_id:algo,input_layer_id:layer.id,overlay_layer_id:overlayAlgorithm(algo)?overlay!.id:null,parameters,output_name:name.trim(),operation_id:operation,expected_input:sourcePin(layer),...(overlayAlgorithm(algo)?{expected_overlay:sourcePin(overlay!)}:{})};
}
export function verifyProcessingReceipt(job:ProcessingJob,request:ProcessingRequest){
 if(!job.id||job.operation_id!==request.operation_id||job.algorithm_id!==request.algorithm_id||job.output_name!==request.output_name||!["queued","running","succeeded","failed","cancelled"].includes(job.status))throw Error("Biên nhận tác vụ không khớp. Thử lại cùng mã thao tác.");
 const matches=(p:ProcessingSourcePin|undefined,prefix:string)=>!p||!!job.input_refs&&job.input_refs[prefix+"_source_id"]===p.source_id&&job.input_refs[prefix+"_content_revision"]===p.content_revision&&job.input_refs[prefix+"_schema_revision"]===p.schema_revision;
 if(!matches(request.expected_input,"input")||!matches(request.expected_overlay,"overlay"))throw Error("Biên nhận không khớp revision nguồn.");
 if(request.algorithm_id==="reproject"&&job.output_crs!==request.parameters.target_srid)throw Error("Biên nhận không khớp CRS đích.");
 return job;
}
export function readPendingProcessing(raw:string|null):ProcessingRequest|null{
 try{
  const x=JSON.parse(raw??"null");if(!x||!supportedAlgorithm(x.algorithm_id)||typeof x.input_layer_id!=="string"||!x.input_layer_id||typeof x.operation_id!=="string"||!/^[0-9a-f-]{36}$/i.test(x.operation_id)||typeof x.output_name!=="string"||!x.output_name.trim()||Array.from(x.output_name).length>200||!x.parameters||typeof x.parameters!=="object"||Array.isArray(x.parameters))return null;
  let parameters:Record<string,unknown>={};const p=x.parameters;
  if(x.algorithm_id==="buffer"){if(typeof p.distance_meters!=="number"||!Number.isFinite(p.distance_meters)||p.distance_meters<.1||p.distance_meters>500000||!Number.isInteger(p.quad_segs)||p.quad_segs<2||p.quad_segs>16)return null;parameters={distance_meters:p.distance_meters,quad_segs:p.quad_segs}}
  if(x.algorithm_id==="dissolve"){if(p.group_by_field!==null&&typeof p.group_by_field!=="string")return null;parameters={group_by_field:p.group_by_field}}
  if(x.algorithm_id==="reproject"){if(!REPROJECT_CRSS.some(code=>code===p.target_srid))return null;parameters={target_srid:p.target_srid}}
  if(x.algorithm_id==="spatial_join"){if(!["intersects","within","contains","touches","overlaps","crosses","equals"].includes(p.predicate)||!["left","inner"].includes(p.join_type)||!["all","first"].includes(p.match_mode))return null;parameters={predicate:p.predicate,join_type:p.join_type,match_mode:p.match_mode}}
  if(analysisTool(x.algorithm_id)){const checked=analysisParameters(x.algorithm_id,p);if(!checked)return null;parameters=checked}
  if(Object.keys(p).length!==Object.keys(parameters).length||Object.keys(p).some(k=>!Object.hasOwn(parameters,k)))return null;
  if(overlayAlgorithm(x.algorithm_id)&&(typeof x.overlay_layer_id!=="string"||!x.overlay_layer_id||x.overlay_layer_id===x.input_layer_id))return null;
  if(!overlayAlgorithm(x.algorithm_id)&&x.overlay_layer_id!==null)return null;
  const input=readPin(x.expected_input),overlay=readPin(x.expected_overlay);
  if(x.expected_input!==undefined&&!input||x.expected_overlay!==undefined&&!overlay||overlay&&(!input||!overlayAlgorithm(x.algorithm_id)||overlay.source_id===input.source_id)||input&&overlayAlgorithm(x.algorithm_id)&&!overlay)return null;
  return {algorithm_id:x.algorithm_id,input_layer_id:x.input_layer_id,overlay_layer_id:overlayAlgorithm(x.algorithm_id)?x.overlay_layer_id:null,parameters,output_name:x.output_name,operation_id:x.operation_id,...(input?{expected_input:input}:{}),...(overlay?{expected_overlay:overlay}:{})};
 }catch{return null}
}
