# OpenVietGIS — Tải xuống và nền tảng
Cập nhật 29/11/2026. Mã nguồn đã hợp nhất các nhánh Desktop, Mobile, AI và Photogrammetry. Trạng thái này không đồng nghĩa đã phát hành bộ cài hoặc đã đồng bộ live.

## Kênh phân phối
- Web: [openvietgis.cloud](https://openvietgis.cloud) — demo, kiểm tra phiên bản live độc lập.
- Bản phát hành: [GitHub Releases](https://github.com/nguyentrieu210/OpenVietGis/releases). Chưa có bản phát hành đa nền tảng đã nghiệm thu tại thời điểm cập nhật.
- Mã nguồn: [main](https://github.com/nguyentrieu210/OpenVietGis/tree/main).

| Nền tảng | Định dạng dự kiến | Theo dõi bản build | Trạng thái |
| --- | --- | --- | --- |
| Windows x64 | .exe NSIS | [Desktop CI](https://github.com/nguyentrieu210/OpenVietGis/actions/workflows/spec076-desktop-package.yml) | Ứng viên chưa ký |
| Linux x64 | .deb | [Desktop CI](https://github.com/nguyentrieu210/OpenVietGis/actions/workflows/spec076-desktop-package.yml) | Ứng viên |
| macOS ARM64 | .dmg | [Desktop CI](https://github.com/nguyentrieu210/OpenVietGis/actions/workflows/spec076-desktop-package.yml) | Chưa ký/notarize |
| Android ARM64 | .apk debug | [Mobile CI](https://github.com/nguyentrieu210/OpenVietGis/actions/workflows/spec073-wave1-flutter.yml) | Chưa phát hành |
| iOS ARM64 | Simulator/unsigned candidate | [iOS CI](https://github.com/nguyentrieu210/OpenVietGis/actions/workflows/spec073-wave7-ios.yml) | Chưa có bản cài ký |

GitHub Actions có thể yêu cầu đăng nhập; artifact thử nghiệm có hạn lưu trữ. Không tải artifact từ workflow lỗi hoặc SHA không xác định. Không coi link workflow là file cài đặt. Không tắt SmartScreen, Gatekeeper hay bảo vệ thiết bị để sử dụng bản chưa nghiệm thu. Chỉ phân phối bộ cài sau kiểm tra bảo mật, giấy phép, SHA-256, nguồn chính xác, signing và rollback phù hợp.

## Hướng dẫn phát triển
- [Desktop](../apps/desktop/README.md) / [SPEC 074](../specs/074-cross-platform-native-desktop/).
- [Mobile](mobile/README.vi.md) / [SPEC 073](../specs/073-native-mobile-platform/).
- [Photogrammetry](../specs/076-tile-native-photogrammetry/).
- [AI Copilot](../specs/021-ai-copilot/) / [AI MCP](../specs/041-ai-mcp/).
- [Chính sách phát hành](community/RELEASE_POLICY.md).
