# OpenVietGIS — Download guide / Hướng dẫn tải

[Download Center](https://openvietgis.cloud/download) · [Release archive](https://openvietgis.cloud/download/archive) · [GitHub Releases](https://github.com/nguyentrieu210/OpenVietGis/releases)

WebGIS runs in a browser. Choose the operating system, CPU architecture and release channel in Download Center. Stable requires release qualification. Preview entries are development candidates; GitHub Actions ZIP artifacts may require sign-in, expire, and are not official installers. Never disable platform security checks to install an unsigned candidate.

Release metadata is maintained in [the shared manifest](../apps/frontend/src/public-site/content.json). It records source commit, archive size/digest, installer checksum when independently verified, signature and qualification status, expiration and evidence links. The web download page validates this metadata before offering an artifact. An archive SHA-256 is not the checksum of the installer inside it. Manifest updates must be reviewed against actual build evidence. No stable build is asserted here.

If an asset is unavailable, use WebGIS or consult the actual build status. Do not download an unverified replacement from a third-party mirror.

## Development and installation references

- [Rust-native quickstart](QUICKSTART.md)
- [Desktop](../apps/desktop/README.md) / [SPEC 074](https://github.com/nguyentrieu210/OpenVietGis/tree/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/074-cross-platform-native-desktop/)
- [Mobile](mobile/README.vi.md) / [SPEC 073](https://github.com/nguyentrieu210/OpenVietGis/tree/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/073-native-mobile-platform/)
- [Photogrammetry](https://github.com/nguyentrieu210/OpenVietGis/tree/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/076-tile-native-photogrammetry/)
- [AI Copilot](https://github.com/nguyentrieu210/OpenVietGis/tree/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/021-ai-copilot/) / [AI MCP](https://github.com/nguyentrieu210/OpenVietGis/tree/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/041-ai-mcp/)
- [Release policy](community/RELEASE_POLICY.md)

## Tiếng Việt

Chọn hệ điều hành, kiến trúc CPU và kênh Stable hoặc Preview tại Trung tâm tải xuống. Stable chỉ xuất hiện khi đáp ứng điều kiện phát hành. Preview là ứng viên kiểm thử, có thể cần đăng nhập GitHub và hết hạn; không mặc định đã ký số, bảo mật hay tương thích với mọi thiết bị. Kiểm tra nguồn, checksum và trạng thái xác minh. Không vô hiệu hóa SmartScreen, Gatekeeper hay cơ chế bảo vệ thiết bị. Nếu không có bản phù hợp, dùng WebGIS. Xem các hướng dẫn nền tảng ở trên.

Current platform scope: [SPEC Index (084–099)](../specs/README.md) ([SPEC 084](../specs/084-product-architecture/spec.md), [SPEC 085](../specs/085-native-identity-kanidm/spec.md)) · Licensing: [LICENSING.md](../LICENSING.md). Earlier release notes remain pinned historical references.
