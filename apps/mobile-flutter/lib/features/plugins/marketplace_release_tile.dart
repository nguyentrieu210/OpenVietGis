import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_mobile/features/plugins/plugin_inventory.dart';

class MarketplaceReleaseTile extends StatelessWidget {
  const MarketplaceReleaseTile({
    super.key,
    required this.row,
    required this.inventory,
    required this.checkInventory,
    required this.busy,
    required this.error,
  });

  final Map<String, dynamic> row;
  final PluginInventory? inventory;
  final VoidCallback? checkInventory;
  final bool busy;
  final String? error;

  @override
  Widget build(BuildContext context) {
    final envelope = row['envelope'] as Map;
    final extension = envelope['extension_key'] as String;
    final version = envelope['version'] as String;
    final permissions = envelope['permissions'] as List;
    final status = inventory?.releaseStatus(extension, version);
    return Card(
      child: ExpansionTile(
        title: Text(
          (row['display_name'] ?? extension).toString(),
          maxLines: 2,
          overflow: TextOverflow.ellipsis,
        ),
        subtitle: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              '${row['publisher_name'] ?? envelope['publisher_id']} · v$version',
            ),
            if (status != null) Text(status),
          ],
        ),
        children: [
          if (status == null && checkInventory != null)
            ListTile(
              title: Text(error ?? 'Trạng thái trong dự án'),
              trailing: busy
                  ? const SizedBox.square(
                      dimension: 20,
                      child: CircularProgressIndicator(),
                    )
                  : TextButton(
                      onPressed: checkInventory,
                      child: Text(error == null ? 'Kiểm tra' : 'Thử lại'),
                    ),
            ),
          ListTile(
            title: const Text('Nền tảng tương thích'),
            subtitle: Text((envelope['platforms'] as List).join(' · ')),
          ),
          ListTile(
            title: const Text('Quyền yêu cầu'),
            subtitle: Text(
              permissions.isEmpty
                  ? 'Không khai báo quyền'
                  : permissions.join('\n'),
            ),
          ),
          ListTile(
            title: const Text('Giấy phép'),
            subtitle: Text(
              row['license_required'] == true
                  ? 'Yêu cầu quyền sử dụng'
                  : 'Không báo yêu cầu giấy phép',
            ),
          ),
          ListTile(
            title: const Text('Digest bản phát hành'),
            subtitle: SelectableText(row['release_digest'].toString()),
          ),
          const ListTile(
            title: Text('Sử dụng trên điện thoại'),
            subtitle: Text(
              'Với gói ký số đã được phê duyệt trên máy, chọn “Mở plugin cục bộ” trong Chợ ứng dụng.',
            ),
          ),
        ],
      ),
    );
  }
}
