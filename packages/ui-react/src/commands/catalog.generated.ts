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
      "gis",
      "start"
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
  },
  {
    "id": "view.browser",
    "group": {
      "vi": "Hiển thị",
      "en": "View"
    },
    "labels": {
      "vi": "Trình duyệt nguồn",
      "en": "Data browser"
    },
    "icon": "database",
    "platforms": [
      "web"
    ],
    "documentTypes": [],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "map.zoom_in",
    "group": {
      "vi": "Bản đồ",
      "en": "Map"
    },
    "labels": {
      "vi": "Phóng to",
      "en": "Zoom in"
    },
    "icon": "zoom-in",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "map.zoom_out",
    "group": {
      "vi": "Bản đồ",
      "en": "Map"
    },
    "labels": {
      "vi": "Thu nhỏ",
      "en": "Zoom out"
    },
    "icon": "zoom-out",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "map.north",
    "group": {
      "vi": "Bản đồ",
      "en": "Map"
    },
    "labels": {
      "vi": "Xoay về hướng Bắc",
      "en": "Reset north"
    },
    "icon": "compass",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "map.saved_view",
    "group": {
      "vi": "Bản đồ",
      "en": "Map"
    },
    "labels": {
      "vi": "Góc nhìn đã lưu",
      "en": "Saved view"
    },
    "icon": "extent",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "map.select",
    "group": {
      "vi": "Bản đồ",
      "en": "Map"
    },
    "labels": {
      "vi": "Chọn đối tượng",
      "en": "Select features"
    },
    "icon": "select",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "map.clear_selection",
    "group": {
      "vi": "Bản đồ",
      "en": "Map"
    },
    "labels": {
      "vi": "Bỏ chọn đối tượng",
      "en": "Clear selection"
    },
    "icon": "clear-selection",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "map.identify",
    "group": {
      "vi": "Bản đồ",
      "en": "Map"
    },
    "labels": {
      "vi": "Nhận dạng đối tượng",
      "en": "Identify features"
    },
    "icon": "identify",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "map.measure_distance",
    "group": {
      "vi": "Bản đồ",
      "en": "Map"
    },
    "labels": {
      "vi": "Đo khoảng cách",
      "en": "Measure distance"
    },
    "icon": "ruler",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "map.measure_area",
    "group": {
      "vi": "Bản đồ",
      "en": "Map"
    },
    "labels": {
      "vi": "Đo diện tích",
      "en": "Measure area"
    },
    "icon": "polygon",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "map.navigation",
    "group": {
      "vi": "Bản đồ",
      "en": "Map"
    },
    "labels": {
      "vi": "Địa điểm và chỉ đường",
      "en": "Places and directions"
    },
    "icon": "route",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "map.compare",
    "group": {
      "vi": "Bản đồ",
      "en": "Map"
    },
    "labels": {
      "vi": "So sánh bản đồ",
      "en": "Compare maps"
    },
    "icon": "compare",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "map.temporal",
    "group": {
      "vi": "Bản đồ",
      "en": "Map"
    },
    "labels": {
      "vi": "Chuỗi thời gian",
      "en": "Temporal view"
    },
    "icon": "clock",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "map.save_configuration",
    "group": {
      "vi": "Bản đồ",
      "en": "Map"
    },
    "labels": {
      "vi": "Lưu bản đồ",
      "en": "Save map configuration"
    },
    "icon": "save",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "view.map_tools",
    "group": {
      "vi": "Bản đồ",
      "en": "Map"
    },
    "labels": {
      "vi": "Công cụ bản đồ",
      "en": "Map tools"
    },
    "icon": "tools",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "layer.transfer",
    "group": {
      "vi": "Lớp",
      "en": "Layer"
    },
    "labels": {
      "vi": "Nhập / xuất dữ liệu",
      "en": "Data transfer"
    },
    "icon": "file-import",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "layer.refresh",
    "group": {
      "vi": "Lớp",
      "en": "Layer"
    },
    "labels": {
      "vi": "Làm mới dữ liệu",
      "en": "Refresh data"
    },
    "icon": "refresh",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "edit.feature_editor",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Biên tập đối tượng",
      "en": "Feature editor"
    },
    "icon": "edit",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "edit.topology",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Kiểm tra tô-pô",
      "en": "Topology"
    },
    "icon": "topology",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "edit.history",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Lịch sử thay đổi",
      "en": "Edit history"
    },
    "icon": "history",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "workspace.raster",
    "group": {
      "vi": "Raster",
      "en": "Raster"
    },
    "labels": {
      "vi": "Raster và địa hình",
      "en": "Raster and terrain"
    },
    "icon": "raster",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "workspace.modeler",
    "group": {
      "vi": "Xử lý",
      "en": "Processing"
    },
    "labels": {
      "vi": "Thiết kế mô hình",
      "en": "Model designer"
    },
    "icon": "model",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "workspace.survey",
    "group": {
      "vi": "Trắc địa",
      "en": "Survey"
    },
    "labels": {
      "vi": "Sổ tính trắc địa",
      "en": "Survey worksheet"
    },
    "icon": "survey",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "view.photogrammetry_tools",
    "group": {
      "vi": "Flycam",
      "en": "Photogrammetry"
    },
    "labels": {
      "vi": "Đo ảnh UAV",
      "en": "UAV photogrammetry"
    },
    "icon": "camera",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "workspace.ai",
    "group": {
      "vi": "AI",
      "en": "AI"
    },
    "labels": {
      "vi": "Trợ lý AI / MCP",
      "en": "AI / MCP assistant"
    },
    "icon": "ai",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "edit.add_point",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Vẽ điểm",
      "en": "Add point"
    },
    "icon": "point",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "edit.add_line",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Vẽ đường",
      "en": "Add line"
    },
    "icon": "line",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "edit.add_polygon",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Vẽ vùng",
      "en": "Add polygon"
    },
    "icon": "polygon",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "edit.vertex",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Sửa đỉnh",
      "en": "Vertex tool"
    },
    "icon": "vertex",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "edit.split",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Tách đối tượng",
      "en": "Split features"
    },
    "icon": "split",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "edit.merge",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Gộp đối tượng",
      "en": "Merge features"
    },
    "icon": "merge",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "edit.move",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Dịch chuyển đối tượng",
      "en": "Move features"
    },
    "icon": "move",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "edit.rotate",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Xoay đối tượng",
      "en": "Rotate feature"
    },
    "icon": "rotate",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "edit.offset",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Tạo đường song song",
      "en": "Offset line"
    },
    "icon": "offset",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  },
  {
    "id": "edit.snap",
    "group": {
      "vi": "Biên tập",
      "en": "Edit"
    },
    "labels": {
      "vi": "Bật/tắt bắt điểm",
      "en": "Toggle snapping"
    },
    "icon": "snap",
    "platforms": [
      "web"
    ],
    "documentTypes": [
      "gis"
    ],
    "capability": null,
    "permission": null,
    "shortcut": null
  }
] as const;
export type CatalogCommand=(typeof commandCatalog)[number];
export type CatalogCommandId=CatalogCommand['id'];
export function commandSpec(id:CatalogCommandId):CatalogCommand{return commandCatalog.find(c=>c.id===id)!}
