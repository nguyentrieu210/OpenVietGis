// Generated from packages/spatial-workspace/commands.json. Do not edit.
class OvgCommandSpec {
 final String id,groupVi,groupEn,labelVi,labelEn,icon; final List<String> platforms,documentTypes; final String? shortcut;
 const OvgCommandSpec({required this.id,required this.groupVi,required this.groupEn,required this.labelVi,required this.labelEn,required this.icon,required this.platforms,required this.documentTypes,this.shortcut});
 String label(bool vi)=>vi?labelVi:labelEn; String group(bool vi)=>vi?groupVi:groupEn; bool supports(String platform)=>platforms.contains(platform);
}
const ovgCommandCatalogVersion=1;
const ovgCommandCatalog=<OvgCommandSpec>[
  OvgCommandSpec(id:'project.new',groupVi:'Tệp',groupEn:'File',labelVi:'Dự án mới',labelEn:'New project',icon:'project-new',platforms:const ['web','desktop','mobile'],documentTypes:const [],shortcut:'ctrl+n'),
  OvgCommandSpec(id:'project.open',groupVi:'Tệp',groupEn:'File',labelVi:'Mở dự án',labelEn:'Open project',icon:'folder-open',platforms:const ['web','desktop','mobile'],documentTypes:const [],shortcut:null),
  OvgCommandSpec(id:'project.save',groupVi:'Tệp',groupEn:'File',labelVi:'Lưu dự án',labelEn:'Save project',icon:'save',platforms:const ['desktop'],documentTypes:const [],shortcut:'ctrl+s'),
  OvgCommandSpec(id:'project.restore',groupVi:'Tệp',groupEn:'File',labelVi:'Khôi phục dự án',labelEn:'Restore project',icon:'restore',platforms:const ['desktop','mobile'],documentTypes:const [],shortcut:null),
  OvgCommandSpec(id:'project.restore_gpkg',groupVi:'Tệp',groupEn:'File',labelVi:'Khôi phục GeoPackage',labelEn:'Restore GeoPackage',icon:'database-restore',platforms:const ['desktop'],documentTypes:const [],shortcut:null),
  OvgCommandSpec(id:'project.backup',groupVi:'Tệp',groupEn:'File',labelVi:'Sao lưu dự án',labelEn:'Back up project',icon:'backup',platforms:const ['desktop','mobile'],documentTypes:const [],shortcut:null),
  OvgCommandSpec(id:'project.close',groupVi:'Tệp',groupEn:'File',labelVi:'Đóng dự án',labelEn:'Close project',icon:'close',platforms:const ['web','desktop','mobile'],documentTypes:const [],shortcut:'ctrl+shift+w'),
  OvgCommandSpec(id:'edit.undo',groupVi:'Biên tập',groupEn:'Edit',labelVi:'Hoàn tác',labelEn:'Undo',icon:'undo',platforms:const ['web','desktop','mobile'],documentTypes:const ['gis'],shortcut:'ctrl+z'),
  OvgCommandSpec(id:'edit.redo',groupVi:'Biên tập',groupEn:'Edit',labelVi:'Làm lại',labelEn:'Redo',icon:'redo',platforms:const ['web','desktop','mobile'],documentTypes:const ['gis'],shortcut:'ctrl+shift+z'),
  OvgCommandSpec(id:'view.layers',groupVi:'Hiển thị',groupEn:'View',labelVi:'Lớp & dữ liệu',labelEn:'Layers and data',icon:'layers',platforms:const ['web','desktop','mobile'],documentTypes:const ['gis'],shortcut:null),
  OvgCommandSpec(id:'view.attributes',groupVi:'Hiển thị',groupEn:'View',labelVi:'Bảng thuộc tính',labelEn:'Attribute table',icon:'table',platforms:const ['web','desktop','mobile'],documentTypes:const ['gis'],shortcut:null),
  OvgCommandSpec(id:'search.open',groupVi:'Hiển thị',groupEn:'View',labelVi:'Tìm kiếm',labelEn:'Search',icon:'search',platforms:const ['web','mobile'],documentTypes:const [],shortcut:null),
  OvgCommandSpec(id:'command.palette',groupVi:'Hiển thị',groupEn:'View',labelVi:'Tìm lệnh',labelEn:'Command palette',icon:'command',platforms:const ['web','desktop'],documentTypes:const [],shortcut:'ctrl+k'),
  OvgCommandSpec(id:'layer.manage',groupVi:'Lớp',groupEn:'Layer',labelVi:'Quản lý lớp',labelEn:'Manage layers',icon:'layers',platforms:const ['web','desktop','mobile'],documentTypes:const ['gis'],shortcut:null),
  OvgCommandSpec(id:'layer.import_geojson',groupVi:'Lớp',groupEn:'Layer',labelVi:'Nhập GeoJSON',labelEn:'Import GeoJSON',icon:'file-import',platforms:const ['web','desktop','mobile'],documentTypes:const ['gis'],shortcut:null),
  OvgCommandSpec(id:'layer.export_geojson',groupVi:'Lớp',groupEn:'Layer',labelVi:'Xuất GeoJSON',labelEn:'Export GeoJSON',icon:'file-export',platforms:const ['web','desktop','mobile'],documentTypes:const ['gis'],shortcut:null),
  OvgCommandSpec(id:'workspace.gis',groupVi:'GIS',groupEn:'GIS',labelVi:'Không gian GIS',labelEn:'GIS workspace',icon:'map',platforms:const ['web','desktop','mobile'],documentTypes:const [],shortcut:null),
  OvgCommandSpec(id:'survey.gps',groupVi:'GIS',groupEn:'GIS',labelVi:'Khảo sát GPS',labelEn:'GPS survey',icon:'gps',platforms:const ['mobile'],documentTypes:const ['gis'],shortcut:null),
  OvgCommandSpec(id:'workspace.cad',groupVi:'CAD',groupEn:'CAD',labelVi:'Không gian CAD',labelEn:'CAD workspace',icon:'drafting',platforms:const ['web','desktop'],documentTypes:const [],shortcut:null),
  OvgCommandSpec(id:'workspace.3d',groupVi:'3D',groupEn:'3D',labelVi:'Không gian 3D',labelEn:'3D workspace',icon:'cube',platforms:const ['web','desktop'],documentTypes:const [],shortcut:null),
  OvgCommandSpec(id:'view.photo',groupVi:'Flycam',groupEn:'Photogrammetry',labelVi:'Bảng xử lý Flycam',labelEn:'Photogrammetry panel',icon:'camera',platforms:const ['desktop'],documentTypes:const ['photo'],shortcut:null),
  OvgCommandSpec(id:'workspace.photo',groupVi:'Flycam',groupEn:'Photogrammetry',labelVi:'Xử lý ảnh Flycam',labelEn:'Photogrammetry workspace',icon:'camera',platforms:const ['desktop'],documentTypes:const [],shortcut:null),
  OvgCommandSpec(id:'workspace.processing',groupVi:'Xử lý',groupEn:'Processing',labelVi:'Công cụ xử lý',labelEn:'Processing tools',icon:'processing',platforms:const ['web','desktop','mobile'],documentTypes:const [],shortcut:null),
  OvgCommandSpec(id:'workspace.plugins',groupVi:'Plugins',groupEn:'Plugins',labelVi:'Plugin & công cụ mở rộng',labelEn:'Plugins and extensions',icon:'extension',platforms:const ['web','desktop','mobile'],documentTypes:const [],shortcut:null),
  OvgCommandSpec(id:'workspace.layout',groupVi:'Cửa sổ',groupEn:'Window',labelVi:'In & xuất bản',labelEn:'Print and layout',icon:'print',platforms:const ['web','desktop'],documentTypes:const [],shortcut:null),
  OvgCommandSpec(id:'window.move_display',groupVi:'Cửa sổ',groupEn:'Window',labelVi:'Di chuyển sang màn hình khác',labelEn:'Move to another display',icon:'monitor',platforms:const ['desktop'],documentTypes:const [],shortcut:null),
  OvgCommandSpec(id:'cloud.connect',groupVi:'Kết nối',groupEn:'Connection',labelVi:'Kết nối máy chủ',labelEn:'Connect server',icon:'cloud',platforms:const ['web','mobile'],documentTypes:const [],shortcut:null),
  OvgCommandSpec(id:'help.diagnostics',groupVi:'Trợ giúp',groupEn:'Help',labelVi:'Chẩn đoán hệ thống',labelEn:'System diagnostics',icon:'diagnostics',platforms:const ['desktop'],documentTypes:const [],shortcut:null)
];
OvgCommandSpec ovgCommandSpec(String id)=>ovgCommandCatalog.firstWhere((c)=>c.id==id);
