import 'dart:convert';
import 'dart:io';

import 'package:device_info_plus/device_info_plus.dart';
import 'package:http/http.dart' as http;
import 'package:package_info_plus/package_info_plus.dart';
import 'package:shared_preferences/shared_preferences.dart';

class UpdateInfo {
  final String currentVersion;
  final String latestVersion;
  final String releaseNotes;
  final String downloadUrl;
  final bool available;
  final bool skipped;

  UpdateInfo({
    required this.currentVersion,
    required this.latestVersion,
    required this.releaseNotes,
    required this.downloadUrl,
    required this.available,
    this.skipped = false,
  });
}

class UpdateService {
  static const String _githubApiUrl =
      'https://api.github.com/repos/VenenoSix24/localtype/releases/latest';
  static const String _skipVersionKey = 'skipped_update_version';

  static Future<UpdateInfo?> checkForUpdate() async {
    final packageInfo = await PackageInfo.fromPlatform();
    final currentVersion = packageInfo.version;

    final response = await http.get(
      Uri.parse(_githubApiUrl),
      headers: {'Accept': 'application/vnd.github.v3+json'},
    ).timeout(const Duration(seconds: 10));

    if (response.statusCode != 200) {
      throw Exception('Failed to check updates: ${response.statusCode}');
    }

    final data = jsonDecode(response.body) as Map<String, dynamic>;
    final tagName = data['tag_name'] as String;
    final latestVersion = tagName.replaceFirst('v', '');
    final releaseNotes = data['body'] as String? ?? '';
    final htmlUrl = data['html_url'] as String? ?? '';

    if (compareVersions(latestVersion, currentVersion) <= 0) {
      return UpdateInfo(
        currentVersion: currentVersion,
        latestVersion: latestVersion,
        releaseNotes: releaseNotes,
        downloadUrl: '',
        available: false,
      );
    }

    final prefs = await SharedPreferences.getInstance();
    final skippedVersion = prefs.getString(_skipVersionKey);
    final skipped = skippedVersion == latestVersion;

    List<String> supportedAbis = const ['arm64-v8a', 'armeabi-v7a', 'x86_64'];
    if (Platform.isAndroid) {
      try {
        final androidInfo = await DeviceInfoPlugin().androidInfo;
        if (androidInfo.supportedAbis.isNotEmpty) {
          supportedAbis = androidInfo.supportedAbis;
        }
      } catch (_) {}
    }

    final assets = data['assets'] as List<dynamic>? ?? [];
    final apkUrl = findApkUrl(assets, supportedAbis: supportedAbis);
    final downloadUrl = apkUrl.isNotEmpty ? apkUrl : htmlUrl;

    return UpdateInfo(
      currentVersion: currentVersion,
      latestVersion: latestVersion,
      releaseNotes: releaseNotes,
      downloadUrl: downloadUrl,
      available: true,
      skipped: skipped,
    );
  }

  static Future<void> skipVersion(String version) async {
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString(_skipVersionKey, version);
  }

  static String findApkUrl(
    List<dynamic> assets, {
    List<String> supportedAbis = const ['arm64-v8a', 'armeabi-v7a', 'x86_64'],
  }) {
    for (final arch in supportedAbis) {
      final match = assets.cast<Map<String, dynamic>>().where(
            (a) {
              final name = (a['name'] as String? ?? '');
              return name.endsWith('.apk') && name.contains(arch);
            },
          );
      if (match.isNotEmpty) {
        return match.first['browser_download_url'] as String? ?? '';
      }
    }
    final anyApk = assets.cast<Map<String, dynamic>>().where(
          (a) => (a['name'] as String? ?? '').endsWith('.apk'),
        );
    return anyApk.isNotEmpty
        ? (anyApk.first['browser_download_url'] as String? ?? '')
        : '';
  }

  static int compareVersions(String a, String b) {
    final cleanA = a.split('-').first;
    final cleanB = b.split('-').first;
    final aParts = cleanA.split('.').map((s) => int.tryParse(s) ?? 0).toList();
    final bParts = cleanB.split('.').map((s) => int.tryParse(s) ?? 0).toList();
    for (var i = 0; i < 3; i++) {
      final aVal = i < aParts.length ? aParts[i] : 0;
      final bVal = i < bParts.length ? bParts[i] : 0;
      if (aVal != bVal) return aVal.compareTo(bVal);
    }
    return 0;
  }
}
