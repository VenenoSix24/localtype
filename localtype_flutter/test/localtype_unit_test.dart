import 'package:flutter_test/flutter_test.dart';
import 'package:localtype/providers/local_type_provider.dart';
import 'package:localtype/services/update_service.dart';

void main() {
  group('UpdateService.compareVersions', () {
    test('compares semver numbers', () {
      expect(UpdateService.compareVersions('1.2.7', '1.2.6'), greaterThan(0));
      expect(UpdateService.compareVersions('1.2.5', '1.2.6'), lessThan(0));
      expect(UpdateService.compareVersions('1.2.6', '1.2.6'), 0);
    });

    test('ignores pre-release suffix', () {
      expect(UpdateService.compareVersions('1.2.6-beta', '1.2.6'), 0);
    });

    test('handles date based versions', () {
      expect(
        UpdateService.compareVersions('2026.12.22-4', '2026.12.22-3'),
        greaterThan(0),
      );
      expect(
        UpdateService.compareVersions('2026.12.22-1', '2026.12.23-1'),
        lessThan(0),
      );
    });
  });

  group('QuickPhrase', () {
    test('round-trips through JSON', () {
      final phrase = QuickPhrase(id: 'p1', label: '问候', content: '你好');
      final restored = QuickPhrase.fromJson(phrase.toJson());
      expect(restored.id, 'p1');
      expect(restored.label, '问候');
      expect(restored.content, '你好');
    });
  });

  group('DiscoveredDevice', () {
    test('keeps discovery fields', () {
      final device = DiscoveredDevice(
        ip: '192.168.1.5',
        name: 'MyMac',
        os: 'macos',
        serverId: 'srv-123',
        discoveredAt: DateTime(2026),
      );
      expect(device.ip, '192.168.1.5');
      expect(device.name, 'MyMac');
      expect(device.os, 'macos');
      expect(device.serverId, 'srv-123');
    });
  });
}
