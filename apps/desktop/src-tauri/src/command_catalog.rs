// Generated from packages/spatial-workspace/commands.json. Do not edit.
use tauri::menu::{Menu,MenuItem,Submenu};
use tauri::{AppHandle,Runtime};
pub const COMMAND_IDS:&[&str]=&["project.new","project.open","project.save","project.restore","project.restore_gpkg","project.backup","project.close","edit.undo","edit.redo","view.layers","view.attributes","command.palette","layer.manage","layer.import_geojson","layer.export_geojson","workspace.gis","workspace.cad","workspace.3d","view.photo","workspace.photo","workspace.processing","workspace.plugins","workspace.layout","window.move_display","window.detach_overview","window.close_detached","help.diagnostics"];
pub fn build_menu<R:Runtime>(handle:&AppHandle<R>)->tauri::Result<Menu<R>>{
    let project_new=MenuItem::with_id(handle,"project.new","Dự án mới",true,Some("CmdOrCtrl+N"))?;
    let project_open=MenuItem::with_id(handle,"project.open","Mở dự án",true,None::<&str>)?;
    let project_save=MenuItem::with_id(handle,"project.save","Lưu dự án",true,Some("CmdOrCtrl+S"))?;
    let project_restore=MenuItem::with_id(handle,"project.restore","Khôi phục dự án",true,None::<&str>)?;
    let project_restore_gpkg=MenuItem::with_id(handle,"project.restore_gpkg","Khôi phục GeoPackage",true,None::<&str>)?;
    let project_backup=MenuItem::with_id(handle,"project.backup","Sao lưu dự án",true,None::<&str>)?;
    let project_close=MenuItem::with_id(handle,"project.close","Đóng dự án",true,Some("CmdOrCtrl+Shift+W"))?;
    let edit_undo=MenuItem::with_id(handle,"edit.undo","Hoàn tác",true,Some("CmdOrCtrl+Z"))?;
    let edit_redo=MenuItem::with_id(handle,"edit.redo","Làm lại",true,Some("CmdOrCtrl+Shift+Z"))?;
    let view_layers=MenuItem::with_id(handle,"view.layers","Lớp & dữ liệu",true,None::<&str>)?;
    let view_attributes=MenuItem::with_id(handle,"view.attributes","Bảng thuộc tính",true,None::<&str>)?;
    let command_palette=MenuItem::with_id(handle,"command.palette","Tìm lệnh",true,Some("CmdOrCtrl+K"))?;
    let layer_manage=MenuItem::with_id(handle,"layer.manage","Quản lý lớp",true,None::<&str>)?;
    let layer_import_geojson=MenuItem::with_id(handle,"layer.import_geojson","Nhập GeoJSON",true,None::<&str>)?;
    let layer_export_geojson=MenuItem::with_id(handle,"layer.export_geojson","Xuất GeoJSON",true,None::<&str>)?;
    let workspace_gis=MenuItem::with_id(handle,"workspace.gis","Không gian GIS",true,None::<&str>)?;
    let workspace_cad=MenuItem::with_id(handle,"workspace.cad","Không gian CAD",true,None::<&str>)?;
    let workspace_3d=MenuItem::with_id(handle,"workspace.3d","Không gian 3D",true,None::<&str>)?;
    let view_photo=MenuItem::with_id(handle,"view.photo","Bảng xử lý Flycam",true,None::<&str>)?;
    let workspace_photo=MenuItem::with_id(handle,"workspace.photo","Xử lý ảnh Flycam",true,None::<&str>)?;
    let workspace_processing=MenuItem::with_id(handle,"workspace.processing","Công cụ xử lý",true,None::<&str>)?;
    let workspace_plugins=MenuItem::with_id(handle,"workspace.plugins","Plugin & công cụ mở rộng",true,None::<&str>)?;
    let workspace_layout=MenuItem::with_id(handle,"workspace.layout","In & xuất bản",true,None::<&str>)?;
    let window_move_display=MenuItem::with_id(handle,"window.move_display","Di chuyển sang màn hình khác",true,None::<&str>)?;
    let window_detach_overview=MenuItem::with_id(handle,"window.detach_overview","Tách tổng quan dự án",true,None::<&str>)?;
    let window_close_detached=MenuItem::with_id(handle,"window.close_detached","Đóng cửa sổ phụ",true,None::<&str>)?;
    let help_diagnostics=MenuItem::with_id(handle,"help.diagnostics","Chẩn đoán hệ thống",true,None::<&str>)?;
    let group_0=Submenu::with_items(handle,"Tệp",true,&[&project_new,&project_open,&project_save,&project_restore,&project_restore_gpkg,&project_backup,&project_close])?;
    let group_1=Submenu::with_items(handle,"Biên tập",true,&[&edit_undo,&edit_redo])?;
    let group_2=Submenu::with_items(handle,"Hiển thị",true,&[&view_layers,&view_attributes,&command_palette])?;
    let group_3=Submenu::with_items(handle,"Lớp",true,&[&layer_manage,&layer_import_geojson,&layer_export_geojson])?;
    let group_4=Submenu::with_items(handle,"GIS",true,&[&workspace_gis])?;
    let group_5=Submenu::with_items(handle,"CAD",true,&[&workspace_cad])?;
    let group_6=Submenu::with_items(handle,"3D",true,&[&workspace_3d])?;
    let group_7=Submenu::with_items(handle,"Flycam",true,&[&view_photo,&workspace_photo])?;
    let group_8=Submenu::with_items(handle,"Xử lý",true,&[&workspace_processing])?;
    let group_9=Submenu::with_items(handle,"Plugins",true,&[&workspace_plugins])?;
    let group_10=Submenu::with_items(handle,"Cửa sổ",true,&[&workspace_layout,&window_move_display,&window_detach_overview,&window_close_detached])?;
    let group_11=Submenu::with_items(handle,"Trợ giúp",true,&[&help_diagnostics])?;
    Menu::with_items(handle,&[&group_0,&group_1,&group_2,&group_3,&group_4,&group_5,&group_6,&group_7,&group_8,&group_9,&group_10,&group_11])
}
