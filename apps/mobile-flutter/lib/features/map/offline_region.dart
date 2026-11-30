import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';

typedef TileCell=({int z,int x,int y});
/// Bounded XYZ raster region. Never use a public map's interactive tile
/// endpoint as an offline download source without an explicit agreement.
List<TileCell> regionTiles(double west,double south,double east,double north,int minZoom,int maxZoom){
 if(![west,south,east,north].every((n)=>n.isFinite)||west< -180||east>180||west>=east||south< -85.05112878||north>85.05112878||south>=north||minZoom<0||maxZoom<minZoom||maxZoom>20)throw ArgumentError('INVALID_REGION');
 int x(double lon,int z)=>(((lon+180)/360)*(1<<z)).floor().clamp(0,(1<<z)-1).toInt();
 int y(double lat,int z){final r=lat*math.pi/180;return (((1-math.log(math.tan(r)+1/math.cos(r))/math.pi)/2)*(1<<z)).floor().clamp(0,(1<<z)-1).toInt();}
 final cells=<TileCell>[];
 for(var z=minZoom;z<=maxZoom;z++){
  final x0=x(west,z),x1=x(east,z),y0=y(north,z),y1=y(south,z);
  if((x1-x0+1)*(y1-y0+1)+cells.length>1000)throw StateError('REGION_TILE_LIMIT');
  for(var a=x0;a<=x1;a++){
   for(var b=y0;b<=y1;b++){
    cells.add((z:z,x:a,y:b));
   }
  }
 }
 return cells;
}
final class RegionSource{
 final String template,format,attribution;
 RegionSource(this.template,this.format,this.attribution){
  final uri=Uri.parse(template.replaceAll('{z}','0').replaceAll('{x}','0').replaceAll('{y}','0'));
  if(uri.scheme!='https'||uri.host.isEmpty||uri.userInfo.isNotEmpty||uri.hasQuery||uri.hasFragment||!['png','jpeg'].contains(format)||attribution.trim().isEmpty||attribution.length>512||['{z}','{x}','{y}'].any((p)=>p.allMatches(template).length!=1)||RegExp(r'[{}]').hasMatch(template.replaceAll('{z}','').replaceAll('{x}','').replaceAll('{y}',''))||uri.host=='tile.openstreetmap.org'||uri.host.endsWith('.tile.openstreetmap.org'))throw ArgumentError('SOURCE_NOT_APPROVED');
 }
 Uri uri(TileCell c)=>Uri.parse(template.replaceAll('{z}','${c.z}').replaceAll('{x}','${c.x}').replaceAll('{y}','${c.y}'));
}
bool validRaster(Uint8List data,String format){
 if(format=='png')return data.length>=8&&List.generate(8,(i)=>data[i]).join(',')=='137,80,78,71,13,10,26,10';
 return format=='jpeg'&&data.length>=4&&data[0]==255&&data[1]==216&&data[2]==255&&data[data.length-2]==255&&data.last==217;
}
final class RegionDownload{
 static const maxBytes=128*1024*1024;
 final HttpClient _http=HttpClient()..connectionTimeout=const Duration(seconds:10)..autoUncompress=false;
 bool _cancelled=false;
 void cancel(){_cancelled=true;_http.close(force:true);}
 Future<void> run(Directory staging,RegionSource source,List<TileCell> cells,{required bool consent,required void Function(int,int) progress})async{
  if(!consent||cells.isEmpty||cells.length>1000||cells.toSet().length!=cells.length)throw StateError('REGION_CONSENT_OR_LIMIT');
  if(await staging.exists())throw StateError('STAGING_EXISTS');
  await staging.create();
  var total=0,count=0;
  try{
   for(final c in cells){
    if(_cancelled)throw StateError('CANCELLED');
    final request=await _http.getUrl(source.uri(c)).timeout(const Duration(seconds:15));
    request.followRedirects=false;request.headers.set('Accept','image/${source.format}');request.headers.set('Accept-Encoding','identity');
    final response=await request.close().timeout(const Duration(seconds:15));
    if(response.statusCode!=200||response.headers.contentType?.mimeType!='image/${source.format}'||response.headers.value('content-encoding')!=null&&response.headers.value('content-encoding')!='identity')throw StateError('TILE_RESPONSE');
    final bytes=BytesBuilder(copy:false);
    await for(final chunk in response.timeout(const Duration(seconds:15))){
     if(_cancelled||bytes.length+chunk.length>4*1024*1024||total+bytes.length+chunk.length>maxBytes)throw StateError('TILE_LIMIT');
     bytes.add(chunk);
    }
    final data=bytes.takeBytes();
    if(!validRaster(data,source.format))throw StateError('INVALID_RASTER');
    await File('${staging.path}/${c.z}-${c.x}-${c.y}.${source.format}').writeAsBytes(data,flush:true);
    total+=data.length;progress(++count,cells.length);
   }
   if(_cancelled)throw StateError('CANCELLED');
   await File('${staging.path}/manifest.json').writeAsString(jsonEncode({'version':1,'format':source.format,'attribution':source.attribution,'count':count,'bytes':total,'tiles':cells.map((c)=>[c.z,c.x,c.y]).toList()}),flush:true);
  }catch(_){await staging.delete(recursive:true);rethrow;}
  finally{_http.close(force:true);}
 }
}
