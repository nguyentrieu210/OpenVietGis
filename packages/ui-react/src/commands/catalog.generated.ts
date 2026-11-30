// Generated from packages/spatial-workspace/commands.json. Do not edit.
export const commandCatalogVersion=1 as const;
export const commandCatalog=[
  {
    "id": "project.new",
    "group": {
      "vi": "Tệp",
      "en": "File"
    },
    "labels": {
      "vi": "Dự án mới",
      "en": "New project"
    },
    "icon": "project-new",
    "platforms": [
      "web",
      "desktop",
      "mobile"
    ],
    "shortcut": "ctrl+n",
    "documentTypes": [],
    "capability": null,
    "permission": null
  },
  {
    "id": "project.open",
    "group": {
      "vi": "Tệp",
      "en": "File"
    },
    "labels": {
      "vi": "Mở dự án",
      "en": "Open project"
    },
    "icon": "folder-open",
    "platforms": [
      "web",
      "desktop",
      "mobile"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "project.save",
    "group": {
      "vi": "Tệp",
      "en": "File"
    },
    "labels": {
      "vi": "Lưu dự án",
      "en": "Save project"
    },
    "icon": "save",
    "platforms": [
      "desktop"
    ],
    "shortcut": "ctrl+s",
    "documentTypes": [],
    "capability": null,
    "permission": null
  },
  {
    "id": "project.restore",
    "group": {
      "vi": "Tệp",
      "en": "File"
    },
    "labels": {
      "vi": "Khôi phục dự án",
      "en": "Restore project"
    },
    "icon": "restore",
    "platforms": [
      "desktop",
      "mobile"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "project.restore_gpkg",
    "group": {
      "vi": "Tệp",
      "en": "File"
    },
    "labels": {
      "vi": "Khôi phục GeoPackage",
      "en": "Restore GeoPackage"
    },
    "icon": "database-restore",
    "platforms": [
      "desktop"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "project.backup",
    "group": {
      "vi": "Tệp",
      "en": "File"
    },
    "labels": {
      "vi": "Sao lưu dự án",
      "en": "Back up project"
    },
    "icon": "backup",
    "platforms": [
      "desktop",
      "mobile"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "project.close",
    "group": {
      "vi": "Tệp",
      "en": "File"
    },
    "labels": {
      "vi": "Đóng dự án",
      "en": "Close project"
    },
    "icon": "close",
    "platforms": [
      "web",
      "desktop",
      "mobile"
    ],
    "shortcut": "ctrl+shift+w",
    "documentTypes": [],
    "capability": null,
    "permission": null
  },
  {
    "id": "edit.undo",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Hoàn tác",
      "en": "Undo"
    },
    "icon": "undo",
    "platforms": [
      "web",
      "desktop",
      "mobile"
    ],
    "documentTypes": [
      "gis"
    ],
    "shortcut": "ctrl+z",
    "capability": null,
    "permission": null
  },
  {
    "id": "edit.redo",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Làm lại",
      "en": "Redo"
    },
    "icon": "redo",
    "platforms": [
      "web",
      "desktop",
      "mobile"
    ],
    "documentTypes": [
      "gis"
    ],
    "shortcut": "ctrl+shift+z",
    "capability": null,
    "permission": null
  },
  {
    "id": "view.layers",
    "group": {
      "vi": "Hiển thị",
      "en": "View"
    },
    "labels": {
      "vi": "Lớp & dữ liệu",
      "en": "Layers and data"
    },
    "icon": "layers",
    "platforms": [
      "web",
      "desktop",
      "mobile"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "view.attributes",
    "group": {
      "vi": "Hiển thị",
      "en": "View"
    },
    "labels": {
      "vi": "Bảng thuộc tính",
      "en": "Attribute table"
    },
    "icon": "table",
    "platforms": [
      "web",
      "desktop",
      "mobile"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "search.open",
    "group": {
      "vi": "Hiển thị",
      "en": "View"
    },
    "labels": {
      "vi": "Tìm kiếm",
      "en": "Search"
    },
    "icon": "search",
    "platforms": [
      "web",
      "mobile"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "command.palette",
    "group": {
      "vi": "Hiển thị",
      "en": "View"
    },
    "labels": {
      "vi": "Tìm lệnh",
      "en": "Command palette"
    },
    "icon": "command",
    "platforms": [
      "web",
      "desktop"
    ],
    "shortcut": "ctrl+k",
    "documentTypes": [],
    "capability": null,
    "permission": null
  },
  {
    "id": "layer.manage",
    "group": {
      "vi": "Lớp",
      "en": "Layer"
    },
    "labels": {
      "vi": "Quản lý lớp",
      "en": "Manage layers"
    },
    "icon": "layers",
    "platforms": [
      "web",
      "desktop",
      "mobile"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "layer.import_geojson",
    "group": {
      "vi": "Lớp",
      "en": "Layer"
    },
    "labels": {
      "vi": "Nhập GeoJSON",
      "en": "Import GeoJSON"
    },
    "icon": "file-import",
    "platforms": [
      "web",
      "desktop",
      "mobile"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "layer.export_geojson",
    "group": {
      "vi": "Lớp",
      "en": "Layer"
    },
    "labels": {
      "vi": "Xuất GeoJSON",
      "en": "Export GeoJSON"
    },
    "icon": "file-export",
    "platforms": [
      "web",
      "desktop",
      "mobile"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "workspace.gis",
    "group": {
      "vi": "GIS",
      "en": "GIS"
    },
    "labels": {
      "vi": "Không gian GIS",
      "en": "GIS workspace"
    },
    "icon": "map",
    "platforms": [
      "web",
      "desktop",
      "mobile"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "survey.gps",
    "group": {
      "vi": "GIS",
      "en": "GIS"
    },
    "labels": {
      "vi": "Khảo sát GPS",
      "en": "GPS survey"
    },
    "icon": "gps",
    "platforms": [
      "mobile"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "workspace.cad",
    "group": {
      "vi": "CAD",
      "en": "CAD"
    },
    "labels": {
      "vi": "Không gian CAD",
      "en": "CAD workspace"
    },
    "icon": "drafting",
    "platforms": [
      "web",
      "desktop"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "workspace.3d",
    "group": {
      "vi": "3D",
      "en": "3D"
    },
    "labels": {
      "vi": "Không gian 3D",
      "en": "3D workspace"
    },
    "icon": "cube",
    "platforms": [
      "web",
      "desktop"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "view.photo",
    "group": {
      "vi": "Flycam",
      "en": "Photogrammetry"
    },
    "labels": {
      "vi": "Bảng xử lý Flycam",
      "en": "Photogrammetry panel"
    },
    "icon": "camera",
    "platforms": [
      "desktop"
    ],
    "documentTypes": [
      "photo"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "workspace.photo",
    "group": {
      "vi": "Flycam",
      "en": "Photogrammetry"
    },
    "labels": {
      "vi": "Xử lý ảnh Flycam",
      "en": "Photogrammetry workspace"
    },
    "icon": "camera",
    "platforms": [
      "desktop"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "workspace.processing",
    "group": {
      "vi": "Xử lý",
      "en": "Processing"
    },
    "labels": {
      "vi": "Công cụ xử lý",
      "en": "Processing tools"
    },
    "icon": "processing",
    "platforms": [
      "web",
      "desktop",
      "mobile"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "workspace.plugins",
    "group": {
      "vi": "Plugins",
      "en": "Plugins"
    },
    "labels": {
      "vi": "Plugin & công cụ mở rộng",
      "en": "Plugins and extensions"
    },
    "icon": "extension",
    "platforms": [
      "web",
      "desktop",
      "mobile"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "workspace.layout",
    "group": {
      "vi": "Cửa sổ",
      "en": "Window"
    },
    "labels": {
      "vi": "In & xuất bản",
      "en": "Print and layout"
    },
    "icon": "print",
    "platforms": [
      "web",
      "desktop"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "window.move_display",
    "group": {
      "vi": "Cửa sổ",
      "en": "Window"
    },
    "labels": {
      "vi": "Di chuyển sang màn hình khác",
      "en": "Move to another display"
    },
    "icon": "monitor",
    "platforms": [
      "desktop"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "window.detach_overview",
    "group": {
      "vi": "Cửa sổ",
      "en": "Window"
    },
    "labels": {
      "vi": "Tách tổng quan dự án",
      "en": "Detach project overview"
    },
    "icon": "window",
    "platforms": [
      "desktop"
    ],
    "capability": "native_window",
    "documentTypes": [],
    "permission": null,
    "shortcut": null
  },
  {
    "id": "window.close_detached",
    "group": {
      "vi": "Cửa sổ",
      "en": "Window"
    },
    "labels": {
      "vi": "Đóng cửa sổ phụ",
      "en": "Close detached windows"
    },
    "icon": "window-close",
    "platforms": [
      "desktop"
    ],
    "capability": "native_window",
    "documentTypes": [],
    "permission": null,
    "shortcut": null
  },
  {
    "id": "cloud.connect",
    "group": {
      "vi": "Kết nối",
      "en": "Connection"
    },
    "labels": {
      "vi": "Kết nối máy chủ",
      "en": "Connect server"
    },
    "icon": "cloud",
    "platforms": [
      "web",
      "mobile"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "help.diagnostics",
    "group": {
      "vi": "Trợ giúp",
      "en": "Help"
    },
    "labels": {
      "vi": "Chẩn đoán hệ thống",
      "en": "System diagnostics"
    },
    "icon": "diagnostics",
    "platforms": [
      "desktop"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  }
] as const;
export type CatalogCommand=(typeof commandCatalog)[number];
export type CatalogCommandId=CatalogCommand['id'];
export function commandSpec(id:CatalogCommandId):CatalogCommand{return commandCatalog.find(c=>c.id===id)!}
