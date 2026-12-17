import 'package:flutter_test/flutter_test.dart';
import 'package:localtype/providers/local_type_provider.dart';
import 'package:localtype/services/update_service.dart';

void main() {
  group('LocalTypeProvider.parseHostAndPort', () {
    test('uses default port for bare IP', () {
      final parsed = LocalTypeProvider.parseHostAndPort(' 192.168.1.10 ');
      expect(parsed?.ip, '192.168.1.10');
      expect(parsed?.port, LocalTypeProvider.defaultPort);
    });

    test('parses inline custom port', () {
      final parsed = LocalTypeProvider.parseHostAndPort('192.168.1.10:9000');
      expect(parsed?.ip, '192.168.1.10');
      expect(parsed?.port, 9000);
    });

    test('rejects invalid port and empty host', () {
      expect(LocalTypeProvider.parseHostAndPort(''), isNull);
      expect(LocalTypeProvider.parseHostAndPort('192.168.1.10:80'), isNull);
      expect(LocalTypeProvider.parseHostAndPort('192.168.1.10:99999'), isNull);
      expect(LocalTypeProvider.parseHostAndPort('192.168.1.10:abc'), isNull);
    });
  });

  group('LocalTypeProvider.parseAddressOrCode', () {
    test('expands quick code with or without hash prefix', () {
      final a = LocalTypeProvider.parseAddressOrCode(
        '101',
        subnetPrefix: '192.168.1.',
      );
      expect(a?.ip, '192.168.1.101');
      expect(a?.port, LocalTypeProvider.defaultPort);

      final b = LocalTypeProvider.parseAddressOrCode(
        '#42:9000',
        subnetPrefix: '10.0.0.',
      );
      expect(b?.ip, '10.0.0.42');
      expect(b?.port, 9000);
    });

    test('supports full IP and rejects out-of-range quick code or missing subnet',
        () {
      final full = LocalTypeProvider.parseAddressOrCode(
        '192.168.50.8:8766',
        subnetPrefix: null,
      );
      expect(full?.ip, '192.168.50.8');
      expect(full?.port, 8766);

      expect(
        LocalTypeProvider.parseAddressOrCode('101', subnetPrefix: null),
        isNull,
      );
      expect(
        LocalTypeProvider.parseAddressOrCode(
          '300',
          subnetPrefix: '192.168.1.',
        ),
        isNull,
      );
    });
  });

  group('LocalTypeProvider.parseDiscoveryResponse', () {
    test('parses 4-field legacy response with default port', () {
      final device = LocalTypeProvider.parseDiscoveryResponse(
        'localtype_server:192.168.1.5|MyMac|macos|srv-123',
      );
      expect(device, isNotNull);
      expect(device!.ip, '192.168.1.5');
      expect(device.name, 'MyMac');
      expect(device.os, 'macos');
      expect(device.serverId, 'srv-123');
      expect(device.port, 8765);
    });

    test('parses 5-field response with custom port', () {
      final device = LocalTypeProvider.parseDiscoveryResponse(
        'localtype_server:192.168.1.5|MyMac|macos|srv-123|9123',
      );
      expect(device, isNotNull);
      expect(device!.port, 9123);
      expect(device.addressLabel, '192.168.1.5:9123');
    });
  });

  group('DiscoveredDevice', () {
    test('prefers alias over raw name', () {
      final device = DiscoveredDevice(
        ip: '192.168.1.2',
        name: 'Desktop-A',
        alias: '办公室电脑',
        discoveredAt: DateTime(2026),
      );
      expect(device.displayName, '办公室电脑');
      expect(device.copyWith(clearAlias: true).displayName, 'Desktop-A');
    });
  });

  group('UpdateService', () {
    test('matches APK by device supported ABI order', () {
      final assets = [
        {
          'name': 'LocalType-arm64-v8a-release.apk',
          'browser_download_url': 'https://example.com/arm64.apk',
        },
        {
          'name': 'LocalType-armeabi-v7a-release.apk',
          'browser_download_url': 'https://example.com/armv7.apk',
        },
        {
          'name': 'LocalType-x86_64-release.apk',
          'browser_download_url': 'https://example.com/x64.apk',
        },
      ];

      expect(
        UpdateService.findApkUrl(assets, supportedAbis: ['armeabi-v7a']),
        'https://example.com/armv7.apk',
      );
      expect(
        UpdateService.findApkUrl(assets, supportedAbis: ['x86_64', 'arm64-v8a']),
        'https://example.com/x64.apk',
      );
    });

    test('compares semver versions ignoring pre-release tag', () {
      expect(UpdateService.compareVersions('1.2.7', '1.2.6'), greaterThan(0));
      expect(UpdateService.compareVersions('1.2.6-beta', '1.2.6'), 0);
      expect(UpdateService.compareVersions('1.2.5', '1.2.6'), lessThan(0));
    });
  });
}
