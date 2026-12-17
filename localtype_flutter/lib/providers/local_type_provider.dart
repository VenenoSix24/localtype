import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:device_info_plus/device_info_plus.dart';
import 'package:flutter/material.dart';
import 'package:package_info_plus/package_info_plus.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:web_socket_channel/io.dart';
import 'package:web_socket_channel/web_socket_channel.dart';

import '../services/update_service.dart';

enum ConnectionStatus { disconnected, connecting, connected, error }

enum AuthStatus { authenticated, unauthenticated, pairingRequired }

class DiscoveredDevice {
  final String ip;
  final int port;
  final String name;
  final String? alias;
  final String? os;
  final String? serverId;
  final DateTime discoveredAt;

  DiscoveredDevice({
    required this.ip,
    this.port = LocalTypeProvider.defaultPort,
    required this.name,
    this.alias,
    this.os,
    this.serverId,
    required this.discoveredAt,
  });

  String get displayName =>
      (alias != null && alias!.trim().isNotEmpty) ? alias!.trim() : name;

  String get addressLabel =>
      port == LocalTypeProvider.defaultPort ? ip : '$ip:$port';

  DiscoveredDevice copyWith({
    String? ip,
    int? port,
    String? name,
    String? alias,
    bool clearAlias = false,
    String? os,
    String? serverId,
    DateTime? discoveredAt,
  }) {
    return DiscoveredDevice(
      ip: ip ?? this.ip,
      port: port ?? this.port,
      name: name ?? this.name,
      alias: clearAlias ? null : (alias ?? this.alias),
      os: os ?? this.os,
      serverId: serverId ?? this.serverId,
      discoveredAt: discoveredAt ?? this.discoveredAt,
    );
  }
}

class QuickPhrase {
  final String id;
  final String label;
  final String content;

  QuickPhrase({
    required this.id,
    required this.label,
    required this.content,
  });

  Map<String, dynamic> toJson() => {
        'id': id,
        'label': label,
        'content': content,
      };

  factory QuickPhrase.fromJson(Map<String, dynamic> json) => QuickPhrase(
        id: json['id'] as String,
        label: json['label'] as String,
        content: json['content'] as String,
      );
}

enum MessageStatus { sending, sent, acked, error }

class MessageModel {
  final String id;
  final String text;
  final DateTime timestamp;
  final bool isSystem;
  MessageStatus status;

  MessageModel({
    required this.id,
    required this.text,
    required this.timestamp,
    this.isSystem = false,
    this.status = MessageStatus.sending,
  });
}

/// LocalType 移动端核心状态管理
class LocalTypeProvider extends ChangeNotifier with WidgetsBindingObserver {
  static const int defaultPort = 8765;
  static const int _heartbeatIntervalSec = 25;
  static const int _heartbeatTimeoutSec = 60;
  static const int _maxReconnectAttempts = 5;

  WebSocketChannel? _channel;
  int _connectionGeneration = 0;
  ConnectionStatus _status = ConnectionStatus.disconnected;
  AuthStatus _authStatus = AuthStatus.unauthenticated;
  final List<String> _logs = [];
  final TextEditingController textController = TextEditingController();
  HttpClient? _client;

  bool _isDarkMode = false;
  bool _useDynamicColor = false;
  Color _seedColor = const Color(0xFF4CAF50);
  String? _deviceId;
  String? _deviceName;
  String? _remoteServerName;
  String? _remoteServerId;
  String? _remoteServerOs;
  Map<String, String> _tokens = {};

  Timer? _heartbeatTimer;
  Timer? _foregroundProbeTimer;
  DateTime? _lastPongAt;
  Timer? _reconnectTimer;
  int _reconnectAttempts = 0;
  String? _lastConnectedIp;
  int _lastConnectedPort = defaultPort;
  String _injectionMethod = 'unicode';

  final List<DiscoveredDevice> _discoveredDevices = [];
  bool _isScanning = false;
  Timer? _scanTimer;
  RawDatagramSocket? _discoverySocket;

  List<DiscoveredDevice> _pairedDevices = [];
  bool _isInitialized = false;

  List<QuickPhrase> _quickPhrases = [];

  int _totalChars = 0;
  int _todayChars = 0;
  String _todayDateKey = '';
  String _pageTransitionType = 'sharedAxisX';
  String _bubbleColorType = 'default';
  bool _useSystemFont = false;

  final List<MessageModel> _messages = [];
  int _msgSeq = 0;

  String? _currentVersion;
  UpdateInfo? _updateInfo;
  String? _updateError;
  bool _isCheckingUpdate = false;

  Function(String)? onPairingRequired;
  Function(String)? onPairingError;

  ConnectionStatus get status => _status;
  AuthStatus get authStatus => _authStatus;
  List<String> get logs => _logs;
  bool get isDarkMode => _isDarkMode;
  String get injectionMethod => _injectionMethod;
  String? get connectedIp => _lastConnectedIp;
  int get connectedPort => _lastConnectedPort;
  String? get connectedAddress => _lastConnectedIp == null
      ? null
      : (_lastConnectedPort == defaultPort
          ? _lastConnectedIp
          : '$_lastConnectedIp:$_lastConnectedPort');
  String? get deviceName => _deviceName;
  String? get remoteServerName => _remoteServerName;
  String? get remoteServerId => _remoteServerId;
  List<DiscoveredDevice> get discoveredDevices => _discoveredDevices;
  List<DiscoveredDevice> get pairedDevices => _pairedDevices;
  bool get isScanning => _isScanning;
  List<QuickPhrase> get quickPhrases => _quickPhrases;
  int get totalChars => _totalChars;
  int get todayChars => _getTodayKey() == _todayDateKey ? _todayChars : 0;
  int get reconnectAttempts => _reconnectAttempts;
  Color get seedColor => _seedColor;
  bool get useSystemFont => _useSystemFont;
  bool get useDynamicColor => _useDynamicColor;
  String get pageTransitionType => _pageTransitionType;
  String get bubbleColorType => _bubbleColorType;
  List<MessageModel> get messages => List.unmodifiable(_messages);
  String get currentVersion => _currentVersion ?? '...';
  UpdateInfo? get updateInfo => _updateInfo;
  String? get updateError => _updateError;
  bool get isCheckingUpdate => _isCheckingUpdate;

  static bool isQuickCodeInput(String raw) {
    final trimmed = raw.trim();
    if (trimmed.isEmpty) return false;
    final host = trimmed.contains(':') ? trimmed.split(':').first.trim() : trimmed;
    return host.startsWith('#') || RegExp(r'^\d{1,3}$').hasMatch(host);
  }

  static ({String ip, int port})? parseAddressOrCode(
    String raw, {
    String? subnetPrefix,
    int fallbackPort = defaultPort,
  }) {
    final trimmed = raw.trim();
    if (trimmed.isEmpty) return null;

    String host = trimmed;
    int port = fallbackPort;

    if (trimmed.contains(':')) {
      final parts = trimmed.split(':');
      if (parts.length != 2) return null;
      host = parts[0].trim();
      final parsedPort = int.tryParse(parts[1].trim());
      if (parsedPort == null || parsedPort < 1024 || parsedPort > 65535) {
        return null;
      }
      port = parsedPort;
    }

    if (host.isEmpty || host.contains(RegExp(r'\s'))) return null;
    if (port < 1024 || port > 65535) return null;

    final isExplicitCode = host.startsWith('#');
    final codeBody = isExplicitCode ? host.substring(1).trim() : host;
    if (isExplicitCode || RegExp(r'^\d{1,3}$').hasMatch(codeBody)) {
      final octet = int.tryParse(codeBody);
      if (octet == null || octet < 0 || octet > 255) return null;
      final prefix = subnetPrefix?.trim() ?? '';
      if (prefix.isEmpty) return null;
      final normalized = prefix.endsWith('.') ? prefix : '$prefix.';
      return (ip: '$normalized$octet', port: port);
    }

    return (ip: host, port: port);
  }

  Future<String?> detectLocalSubnet() async {
    try {
      final interfaces = await NetworkInterface.list(
        includeLinkLocal: false,
        type: InternetAddressType.IPv4,
      );
      const skipPrefixes = [
        'tun',
        'utun',
        'ppp',
        'rmnet',
        'ccmni',
        'dummy',
        'lo',
        'docker',
        'br-',
      ];
      String? fallback;
      for (final iface in interfaces) {
        final name = iface.name.toLowerCase();
        if (skipPrefixes.any((p) => name.startsWith(p))) continue;
        for (final addr in iface.addresses) {
          final parts = addr.address.split('.');
          if (parts.length != 4) continue;
          final prefix = '${parts[0]}.${parts[1]}.${parts[2]}.';
          if (name.startsWith('wlan') ||
              name.startsWith('en') ||
              name.startsWith('wifi')) {
            return prefix;
          }
          fallback ??= prefix;
        }
      }
      return fallback;
    } catch (_) {
      return null;
    }
  }

  static ({String ip, int port})? parseHostAndPort(String raw,
      {int fallbackPort = defaultPort}) {
    final trimmed = raw.trim();
    if (trimmed.isEmpty) return null;

    String host = trimmed;
    int port = fallbackPort;

    if (trimmed.contains(':')) {
      final parts = trimmed.split(':');
      if (parts.length != 2) return null;
      host = parts[0].trim();
      final parsedPort = int.tryParse(parts[1].trim());
      if (parsedPort == null || parsedPort < 1024 || parsedPort > 65535) {
        return null;
      }
      port = parsedPort;
    }

    if (host.isEmpty || host.contains(RegExp(r'\s'))) return null;
    if (port < 1024 || port > 65535) return null;
    return (ip: host, port: port);
  }

  static DiscoveredDevice? parseDiscoveryResponse(String message) {
    final trimmed = message.trim();
    if (!trimmed.startsWith('localtype_server:')) return null;
    final content = trimmed.substring('localtype_server:'.length);
    final parts = content.split('|');
    if (parts.isEmpty || parts[0].trim().isEmpty) return null;

    final ip = parts[0].trim();
    final serverName = parts.length > 1 && parts[1].trim().isNotEmpty
        ? parts[1].trim()
        : 'LocalType Server';
    final osName =
        parts.length > 2 && parts[2].trim().isNotEmpty ? parts[2].trim() : 'desktop';
    final serverId =
        parts.length > 3 && parts[3].trim().isNotEmpty ? parts[3].trim() : null;
    int port = defaultPort;
    if (parts.length > 4) {
      final parsed = int.tryParse(parts[4].trim());
      if (parsed != null && parsed >= 1024 && parsed <= 65535) {
        port = parsed;
      }
    }

    return DiscoveredDevice(
      ip: ip,
      port: port,
      name: serverName,
      os: osName,
      serverId: serverId,
      discoveredAt: DateTime.now(),
    );
  }

  static String _generateUuidV4() {
    final rng = Random.secure();
    final bytes = List<int>.generate(16, (_) => rng.nextInt(256));
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    String hex(int start, int end) => bytes
        .sublist(start, end)
        .map((b) => b.toRadixString(16).padLeft(2, '0'))
        .join();
    return '${hex(0, 4)}-${hex(4, 6)}-${hex(6, 8)}-${hex(8, 10)}-${hex(10, 16)}';
  }

  void deleteMessages(List<String> ids) {
    _messages.removeWhere((m) => ids.contains(m.id));
    notifyListeners();
  }

  LocalTypeProvider() {
    WidgetsBinding.instance.addObserver(this);
    _init();
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _stopHeartbeat();
    _stopReconnect();
    stopDeviceDiscovery();
    _channel?.sink.close();
    textController.dispose();
    _client?.close();
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.resumed) {
      if (!_isInitialized) return;
      addLog('应用回到前台，检查连接状态...');
      if (_lastConnectedIp == null) return;

      if (_status == ConnectionStatus.disconnected ||
          _status == ConnectionStatus.error) {
        addLog('检测到断开，正在重连...');
        _reconnectAttempts = 0;
        connect(_lastConnectedIp!, port: _lastConnectedPort);
      } else if (_status == ConnectionStatus.connected && _channel != null) {
        _probeActiveConnection();
      }
    }
  }

  void _probeActiveConnection() {
    final probeSentAt = DateTime.now();
    try {
      _channel?.sink.add(jsonEncode({'type': 'ping'}));
    } catch (_) {
      _handleConnectionLost('连接已失效，正在重连...');
      return;
    }

    _foregroundProbeTimer?.cancel();
    _foregroundProbeTimer = Timer(const Duration(seconds: 5), () {
      if (_status != ConnectionStatus.connected) return;
      if (_lastPongAt == null || _lastPongAt!.isBefore(probeSentAt)) {
        _handleConnectionLost('后台恢复探测超时，正在重连...');
      }
    });
  }

  Future<void> _init() async {
    final prefs = await SharedPreferences.getInstance();
    _deviceId = prefs.getString('device_id');
    _deviceName = prefs.getString('device_name');
    _isDarkMode = prefs.getBool('is_dark_mode') ?? false;

    final tokensJson = prefs.getString('auth_tokens');
    if (tokensJson != null) {
      try {
        final Map<String, dynamic> decoded = jsonDecode(tokensJson);
        _tokens = decoded.map((key, value) => MapEntry(key, value.toString()));
      } catch (e) {
        addLog('加载 Tokens 失败: $e');
      }
    }
    _useDynamicColor = prefs.getBool('use_dynamic_color') ?? false;
    _injectionMethod = prefs.getString('injection_method') ?? 'unicode';
    final savedColor = prefs.getInt('seed_color');
    if (savedColor != null) {
      _seedColor = Color(savedColor);
    }

    if (_deviceId == null || _deviceId!.isEmpty) {
      _deviceId = _generateUuidV4();
      await prefs.setString('device_id', _deviceId!);
    }

    if (_deviceName == null || _deviceName!.isEmpty) {
      try {
        final deviceInfo = DeviceInfoPlugin();
        if (Platform.isAndroid) {
          final androidInfo = await deviceInfo.androidInfo;
          _deviceName = '${androidInfo.brand} ${androidInfo.model}'.trim();
        } else if (Platform.isIOS) {
          final iosInfo = await deviceInfo.iosInfo;
          _deviceName = iosInfo.name.trim();
        }
      } catch (_) {}
      if (_deviceName == null || _deviceName!.isEmpty) {
        _deviceName = 'LocalType Mobile';
      }
      await prefs.setString('device_name', _deviceName!);
    }

    final phrasesJson = prefs.getString('quick_phrases');
    if (phrasesJson != null) {
      try {
        final List<dynamic> decoded = jsonDecode(phrasesJson);
        _quickPhrases = decoded.map((e) => QuickPhrase.fromJson(e)).toList();
      } catch (e) {
        addLog('加载快捷短语失败: $e');
      }
    }

    _totalChars = prefs.getInt('total_chars') ?? 0;
    _todayDateKey = _getTodayKey();
    _todayChars = prefs.getInt('today_chars_$_todayDateKey') ?? 0;

    _pageTransitionType =
        prefs.getString('page_transition_type') ?? 'sharedAxisX';
    _bubbleColorType = prefs.getString('bubble_color_type') ?? 'default';
    _useSystemFont = prefs.getBool('use_system_font') ?? false;

    await _loadPairedDevices();

    final packageInfo = await PackageInfo.fromPlatform();
    _currentVersion = packageInfo.version;

    _isInitialized = true;
    notifyListeners();

    checkForUpdate(silent: true);
  }

  // ==================== 已配对设备 ====================

  Future<void> _loadPairedDevices() async {
    final prefs = await SharedPreferences.getInstance();
    final jsonList = prefs.getStringList('paired_devices');
    if (jsonList != null) {
      try {
        _pairedDevices = jsonList.map((str) {
          final data = jsonDecode(str) as Map<String, dynamic>;
          final rawPort = data['port'];
          final parsedPort =
              rawPort is int && rawPort >= 1024 && rawPort <= 65535
                  ? rawPort
                  : defaultPort;
          return DiscoveredDevice(
            ip: data['ip'] as String,
            port: parsedPort,
            name: (data['name'] as String?) ?? 'Unknown',
            alias: data['alias'] as String?,
            os: data['os'] as String?,
            serverId: data['serverId'] as String?,
            discoveredAt:
                DateTime.tryParse((data['discoveredAt'] as String?) ?? '') ??
                    DateTime.now(),
          );
        }).toList();
      } catch (e) {
        addLog('加载已配对设备出错: $e');
      }
    }
  }

  int _findPairedIndex(String ip, {String? serverId}) {
    if (serverId != null && serverId.isNotEmpty) {
      final byId = _pairedDevices.indexWhere((d) => d.serverId == serverId);
      if (byId != -1) return byId;
    }
    return _pairedDevices.indexWhere((d) => d.ip == ip);
  }

  Future<void> _savePairedDevice(
    String ip,
    String name,
    String? os,
    String? serverId, {
    int port = defaultPort,
  }) async {
    final index = _findPairedIndex(ip, serverId: serverId);
    if (index != -1) {
      final existing = _pairedDevices[index];
      _pairedDevices[index] = existing.copyWith(
        ip: ip,
        port: port,
        name: name,
        os: os ?? existing.os,
        serverId: serverId ?? existing.serverId,
        discoveredAt: DateTime.now(),
      );
    } else {
      _pairedDevices.insert(
        0,
        DiscoveredDevice(
          ip: ip,
          port: port,
          name: name,
          os: os,
          serverId: serverId,
          discoveredAt: DateTime.now(),
        ),
      );
    }

    await _persistPairedDevices();
  }

  Future<void> _persistPairedDevices() async {
    final prefs = await SharedPreferences.getInstance();
    final jsonList = _pairedDevices
        .map((d) => jsonEncode({
              'ip': d.ip,
              'port': d.port,
              'name': d.name,
              'alias': d.alias,
              'os': d.os,
              'serverId': d.serverId,
              'discoveredAt': d.discoveredAt.toIso8601String(),
            }))
        .toList();
    await prefs.setStringList('paired_devices', jsonList);
    notifyListeners();
  }

  Future<void> unpairDevice(String ip, {String? serverId}) async {
    try {
      final idx = _findPairedIndex(ip, serverId: serverId);
      final targetPort = idx != -1 ? _pairedDevices[idx].port : defaultPort;
      final savedToken =
          (serverId != null ? _tokens[serverId] : null) ?? _tokens[ip];

      _pairedDevices.removeWhere(
          (d) => d.ip == ip || (serverId != null && d.serverId == serverId));
      if (serverId != null) _tokens.remove(serverId);
      _tokens.remove(ip);
      notifyListeners();

      await _persistPairedDevices();
      await _saveTokens();

      final isCurrent = _lastConnectedIp == ip ||
          (serverId != null && _remoteServerId == serverId);
      if (isCurrent) {
        if (_channel != null) {
          try {
            _channel!.sink.add(jsonEncode({'type': 'unpair'}));
            await Future.delayed(const Duration(milliseconds: 120));
          } catch (_) {}
        }
        disconnect();
      } else if (savedToken != null && _deviceId != null) {
        unawaited(_sendRemoteUnpair(ip, targetPort, savedToken));
      }
    } catch (e) {
      addLog('解除配对失败: $e');
    }
  }

  Future<void> _sendRemoteUnpair(String ip, int port, String token) async {
    final client = HttpClient()
      ..badCertificateCallback =
          ((X509Certificate cert, String host, int port) => true)
      ..connectionTimeout = const Duration(seconds: 2);
    WebSocket? ws;
    try {
      ws = await WebSocket.connect('wss://$ip:$port', customClient: client)
          .timeout(const Duration(seconds: 2));
      ws.add(jsonEncode({
        'type': 'auth',
        'device_id': _deviceId,
        'token': token,
        'os': Platform.operatingSystem,
      }));
      await for (final raw in ws.timeout(const Duration(seconds: 2))) {
        final decoded = jsonDecode(raw as String) as Map<String, dynamic>;
        final type = decoded['type'];
        if (type == 'authsuccess') {
          ws.add(jsonEncode({'type': 'unpair'}));
          await Future.delayed(const Duration(milliseconds: 120));
          break;
        } else if (type == 'authfailed' || type == 'unpaired') {
          break;
        }
      }
    } catch (_) {
    } finally {
      try {
        await ws?.close();
      } catch (_) {}
      client.close(force: true);
    }
  }

  Future<void> renamePairedDevice(
    String ip,
    String newAlias, {
    String? serverId,
  }) async {
    final index = _findPairedIndex(ip, serverId: serverId);
    if (index != -1) {
      final d = _pairedDevices[index];
      final trimmed = newAlias.trim();
      _pairedDevices[index] = d.copyWith(
        alias: trimmed.isEmpty ? null : trimmed,
        clearAlias: trimmed.isEmpty,
      );
      await _persistPairedDevices();
      final isCurrent = _lastConnectedIp == ip ||
          (serverId != null && _remoteServerId == serverId);
      if (isCurrent) {
        _remoteServerName = _pairedDevices[index].displayName;
      }
      notifyListeners();
    }
  }

  String _getTodayKey() {
    final now = DateTime.now();
    return '${now.year}-${now.month.toString().padLeft(2, '0')}-${now.day.toString().padLeft(2, '0')}';
  }

  void setDeviceName(String name) async {
    final trimmed = name.trim();
    if (trimmed.isEmpty) return;
    _deviceName = trimmed;
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString('device_name', trimmed);
    notifyListeners();
  }

  // ==================== 日志 ====================

  void addLog(String log) {
    final now = DateTime.now();
    final timeStr =
        '${now.hour.toString().padLeft(2, '0')}:${now.minute.toString().padLeft(2, '0')}:${now.second.toString().padLeft(2, '0')}';
    _logs.insert(0, '[$timeStr] $log');
    if (_logs.length > 200) _logs.removeRange(200, _logs.length);
    notifyListeners();
  }

  // ==================== 偏好设置 ====================

  void toggleTheme(bool value) async {
    _isDarkMode = value;
    final prefs = await SharedPreferences.getInstance();
    await prefs.setBool('is_dark_mode', value);
    notifyListeners();
  }

  void setThemeColor(Color color) async {
    _seedColor = color;
    final prefs = await SharedPreferences.getInstance();
    await prefs.setInt('seed_color', color.toARGB32());
    notifyListeners();
  }

  void setUseDynamicColor(bool value) async {
    _useDynamicColor = value;
    final prefs = await SharedPreferences.getInstance();
    await prefs.setBool('use_dynamic_color', value);
    notifyListeners();
  }

  void setInjectionMethod(String method) async {
    _injectionMethod = method;
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString('injection_method', method);
    notifyListeners();
  }

  Future<void> setPageTransitionType(String type) async {
    _pageTransitionType = type;
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString('page_transition_type', type);
    notifyListeners();
  }

  Future<void> setUseSystemFont(bool value) async {
    _useSystemFont = value;
    final prefs = await SharedPreferences.getInstance();
    await prefs.setBool('use_system_font', value);
    notifyListeners();
  }

  void setBubbleColorType(String type) async {
    _bubbleColorType = type;
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString('bubble_color_type', type);
    notifyListeners();
  }

  // ==================== 设备发现 ====================

  Future<void> startDeviceDiscovery() async {
    if (_isScanning) return;
    _isScanning = true;
    _discoveredDevices.clear();
    notifyListeners();
    addLog('开始扫描局域网设备...');

    await _performScan();

    _scanTimer?.cancel();
    _scanTimer = Timer(const Duration(seconds: 3), stopDeviceDiscovery);
  }

  Future<void> _performScan() async {
    try {
      _discoverySocket?.close();
      final data = utf8.encode('localtype_discovery');
      final socket = await RawDatagramSocket.bind(InternetAddress.anyIPv4, 0);
      _discoverySocket = socket;
      socket.broadcastEnabled = true;

      socket.send(data, InternetAddress('255.255.255.255'), 45678);

      try {
        final interfaces = await NetworkInterface.list(
          includeLinkLocal: false,
          type: InternetAddressType.IPv4,
        );
        for (final iface in interfaces) {
          for (final addr in iface.addresses) {
            final parts = addr.address.split('.');
            if (parts.length == 4) {
              final broadcast = '${parts[0]}.${parts[1]}.${parts[2]}.255';
              socket.send(data, InternetAddress(broadcast), 45678);
            }
          }
        }
      } catch (e) {
        debugPrint('获取网卡列表失败: $e');
      }

      socket.listen((RawSocketEvent e) async {
        try {
          final d = socket.receive();
          if (d == null) return;

          final message = utf8.decode(d.data, allowMalformed: true);
          final device = parseDiscoveryResponse(message);
          if (device == null) return;

          final existingIdx = _discoveredDevices.indexWhere((dev) =>
              (device.serverId != null && dev.serverId == device.serverId) ||
              (dev.ip == device.ip && dev.port == device.port));
          if (existingIdx == -1) {
            _discoveredDevices.add(device);
            addLog(
                '发现设备: ${device.name} (${device.addressLabel}) [${device.os}]');
          } else {
            _discoveredDevices[existingIdx] = device;
          }
          notifyListeners();

          final pairedIndex =
              _findPairedIndex(device.ip, serverId: device.serverId);
          if (pairedIndex != -1) {
            final p = _pairedDevices[pairedIndex];
            if (p.ip != device.ip ||
                p.port != device.port ||
                p.name != device.name ||
                p.os != device.os ||
                p.serverId != device.serverId) {
              await _savePairedDevice(
                device.ip,
                device.name,
                device.os,
                device.serverId,
                port: device.port,
              );
              final isTarget = (_remoteServerId != null &&
                      _remoteServerId == device.serverId) ||
                  _lastConnectedIp == p.ip;
              if (isTarget &&
                  (_status == ConnectionStatus.error ||
                      _status == ConnectionStatus.connecting)) {
                _lastConnectedIp = device.ip;
                _lastConnectedPort = device.port;
              }
            }
          }
        } catch (err) {
          debugPrint('解析广播响应失败: $err');
        }
      });
    } catch (e) {
      addLog('扫描错误: $e');
    }
  }

  void stopDeviceDiscovery() {
    _scanTimer?.cancel();
    _scanTimer = null;
    _discoverySocket?.close();
    _discoverySocket = null;
    if (_isScanning) {
      _isScanning = false;
      notifyListeners();
    }
  }

  // ==================== 连接 ====================

  Future<void> connect(
    String rawIp, {
    int port = defaultPort,
    bool isRetry = false,
  }) async {
    final parsed = parseHostAndPort(rawIp, fallbackPort: port);
    if (parsed == null) {
      addLog('请输入有效的 IP 地址和端口');
      return;
    }

    final ip = parsed.ip;
    final targetPort = parsed.port;

    if (!_isInitialized) {
      addLog('正在加载配置，请稍候...');
      return;
    }

    if (_status == ConnectionStatus.connected &&
        _lastConnectedIp == ip &&
        _lastConnectedPort == targetPort) {
      return;
    }
    if (_status == ConnectionStatus.connecting &&
        !isRetry &&
        _lastConnectedIp == ip &&
        _lastConnectedPort == targetPort) {
      return;
    }

    if (_reconnectAttempts == 1 && !_isScanning) {
      unawaited(startDeviceDiscovery());
    }

    _reconnectTimer?.cancel();
    _reconnectTimer = null;
    if (!isRetry) {
      _reconnectAttempts = 0;
    }

    final generation = ++_connectionGeneration;
    _channel?.sink.close();
    _cleanupConnection();

    _lastConnectedIp = ip;
    _lastConnectedPort = targetPort;
    _status = ConnectionStatus.connecting;
    _authStatus = AuthStatus.unauthenticated;
    notifyListeners();
    addLog('正在连接 wss://$ip:$targetPort...');

    try {
      _client ??= HttpClient()
        ..badCertificateCallback =
            ((X509Certificate cert, String host, int port) => true)
        ..connectionTimeout = const Duration(seconds: 10);

      final webSocket = await WebSocket.connect(
        'wss://$ip:$targetPort',
        customClient: _client,
      );

      if (generation != _connectionGeneration) {
        await webSocket.close();
        return;
      }

      final channel = IOWebSocketChannel(webSocket);
      _channel = channel;
      _status = ConnectionStatus.connected;
      _lastPongAt = DateTime.now();

      String nameToSave = '桌面端 ($ip)';
      String? serverId;
      String? os;

      final discoveredMatch = _discoveredDevices
          .where((d) => d.ip == ip && d.port == targetPort);
      if (discoveredMatch.isNotEmpty) {
        final d = discoveredMatch.first;
        nameToSave = d.name;
        serverId = d.serverId;
        os = d.os;
        final pairedIdx = _findPairedIndex(ip, serverId: serverId);
        if (pairedIdx != -1) {
          nameToSave = _pairedDevices[pairedIdx].displayName;
        }
      } else {
        final pairedMatch = _pairedDevices.where((d) => d.ip == ip);
        if (pairedMatch.isNotEmpty) {
          final d = pairedMatch.first;
          nameToSave = d.displayName;
          serverId = d.serverId;
          os = d.os;
        }
      }
      _remoteServerName = nameToSave;
      _remoteServerId = serverId;
      _remoteServerOs = os;

      String? matchedToken;
      if (serverId != null) {
        matchedToken = _tokens[serverId];
      }
      matchedToken ??= _tokens[ip];

      _addSystemMessage('已连接到 $_remoteServerName');
      _reconnectAttempts = 0;

      addLog('已连接到 $_remoteServerName');
      notifyListeners();

      _startHeartbeat();

      if (matchedToken != null) {
        _sendAuth(matchedToken);
      } else {
        _requestPairing();
      }

      channel.stream.listen(
        (message) {
          if (generation != _connectionGeneration || _channel != channel) {
            return;
          }
          _lastPongAt = DateTime.now();
          _foregroundProbeTimer?.cancel();
          _handleMessage(message);
        },
        onError: (error) {
          if (generation != _connectionGeneration || _channel != channel) {
            return;
          }
          _status = ConnectionStatus.error;
          addLog('连接错误: $error');
          _cleanupConnection();
          _scheduleReconnect();
          notifyListeners();
        },
        onDone: () {
          if (generation != _connectionGeneration || _channel != channel) {
            return;
          }
          if (_status != ConnectionStatus.disconnected) {
            addLog('连接意外断开');
            _status = ConnectionStatus.disconnected;
            _authStatus = AuthStatus.unauthenticated;
            _cleanupConnection();
            _scheduleReconnect();
          } else {
            addLog('已断开连接');
            _cleanupConnection();
          }
          notifyListeners();
        },
      );
    } catch (e) {
      if (generation != _connectionGeneration) return;
      _status = ConnectionStatus.error;
      addLog('连接失败: $e');
      _cleanupConnection();
      _scheduleReconnect();
      notifyListeners();
    }
  }

  void _handleConnectionLost(String logMsg) {
    addLog(logMsg);
    _channel?.sink.close();
    _cleanupConnection();
    _status = ConnectionStatus.disconnected;
    _authStatus = AuthStatus.unauthenticated;
    _scheduleReconnect();
    notifyListeners();
  }

  Future<void> _handleMessage(dynamic message) async {
    try {
      final Map<String, dynamic> msg = jsonDecode(message as String);
      switch (msg['type']) {
        case 'pong':
          break;
        case 'pairingcoderequired':
          addLog('需要配对验证码，请查看电脑端弹窗');
          _authStatus = AuthStatus.pairingRequired;
          notifyListeners();
          onPairingRequired?.call('请输入电脑端显示的验证码');
          break;
        case 'pairingsuccess':
          final connectedIp = _lastConnectedIp;
          if (connectedIp == null) break;

          final token = msg['token'] as String?;
          final serverOs = msg['os'] as String?;
          final serverName = msg['name'] as String?;
          final serverId = msg['server_id'] as String?;
          if (serverOs != null && serverOs.isNotEmpty) {
            _remoteServerOs = serverOs;
          }
          if (serverId != null && serverId.isNotEmpty) {
            _remoteServerId = serverId;
          }
          if (serverName != null && serverName.isNotEmpty) {
            final idx = _findPairedIndex(connectedIp, serverId: _remoteServerId);
            if (idx != -1 && _pairedDevices[idx].alias != null) {
              _remoteServerName = _pairedDevices[idx].displayName;
            } else {
              _remoteServerName = serverName;
            }
          }

          if (token != null) {
            final id = _remoteServerId ?? connectedIp;
            await _saveToken(id, token);
            if (_remoteServerId != null && _tokens.containsKey(connectedIp)) {
              _tokens.remove(connectedIp);
              await _saveTokens();
            }
          }

          await _savePairedDevice(
            connectedIp,
            serverName ?? _remoteServerName ?? '桌面端 ($connectedIp)',
            _remoteServerOs,
            _remoteServerId,
            port: _lastConnectedPort,
          );
          _authStatus = AuthStatus.authenticated;
          addLog('配对成功！');
          notifyListeners();
          break;
        case 'authsuccess':
          final connectedIp = _lastConnectedIp;
          final serverOs = msg['os'] as String?;
          final serverName = msg['name'] as String?;
          final serverId = msg['server_id'] as String?;

          if (serverOs != null && serverOs.isNotEmpty) {
            _remoteServerOs = serverOs;
          }
          if (serverId != null && serverId.isNotEmpty) {
            if (_remoteServerId == null &&
                connectedIp != null &&
                _tokens.containsKey(connectedIp)) {
              final token = _tokens.remove(connectedIp);
              if (token != null) {
                _tokens[serverId] = token;
                await _saveTokens();
              }
            }
            _remoteServerId = serverId;
          }
          if (serverName != null && serverName.isNotEmpty) {
            final idx = connectedIp != null
                ? _findPairedIndex(connectedIp, serverId: _remoteServerId)
                : -1;
            if (idx != -1 && _pairedDevices[idx].alias != null) {
              _remoteServerName = _pairedDevices[idx].displayName;
            } else {
              _remoteServerName = serverName;
            }
          }

          _authStatus = AuthStatus.authenticated;
          if (connectedIp != null) {
            await _savePairedDevice(
              connectedIp,
              serverName ?? _remoteServerName ?? '桌面端 ($connectedIp)',
              _remoteServerOs,
              _remoteServerId,
              port: _lastConnectedPort,
            );
          }
          addLog('认证成功');
          notifyListeners();
          break;
        case 'authfailed':
          addLog('认证失败，令牌已失效或设备已被移除');
          await _clearRemotePairing(_remoteServerId, _lastConnectedIp);
          disconnect();
          break;
        case 'unpaired':
          _addSystemMessage('连接已撤销或已解除配对');
          await _clearRemotePairing(_remoteServerId, _lastConnectedIp);
          disconnect();
          break;
        case 'portchanged':
          final rawPort = msg['port'];
          final newPort = rawPort is int ? rawPort : int.tryParse('$rawPort');
          final targetIp = _lastConnectedIp;
          final targetServerId = _remoteServerId;
          if (newPort != null &&
              newPort >= 1024 &&
              newPort <= 65535 &&
              targetIp != null) {
            addLog('电脑端端口已切换至 $newPort，正在重新连接...');
            final idx = _findPairedIndex(targetIp, serverId: targetServerId);
            if (idx != -1) {
              _pairedDevices[idx] =
                  _pairedDevices[idx].copyWith(port: newPort);
              await _persistPairedDevices();
            }
            await connect(targetIp, port: newPort);
          }
          break;
        case 'ack':
          final msgId = msg['msg_id'];
          final ok = msg['ok'] as bool? ?? true;
          final index = _messages.indexWhere((m) => m.id == msgId);
          if (index != -1) {
            _messages[index].status =
                ok ? MessageStatus.acked : MessageStatus.error;
            if (!ok && msg['error'] != null) {
              addLog('桌面端注入失败: ${msg['error']}');
            }
            notifyListeners();
          }
          break;
        case 'error':
          final errText = (msg['message'] as String?) ?? '未知错误';
          addLog('服务端错误: $errText');
          if (_authStatus == AuthStatus.pairingRequired) {
            onPairingError?.call(errText);
          }
          break;
        default:
          addLog('收到: $message');
      }
    } catch (_) {
      addLog('收到: $message');
    }
  }

  void _sendAuth(String token) {
    if (_channel == null) return;
    addLog('正在认证...');
    _channel!.sink.add(jsonEncode({
      'type': 'auth',
      'device_id': _deviceId,
      'token': token,
      'os': Platform.operatingSystem
    }));
  }

  void _requestPairing() {
    if (_channel == null) return;
    addLog('请求配对...');
    _channel!.sink.add(jsonEncode({
      'type': 'requestpairing',
      'device_name': _deviceName,
      'device_id': _deviceId,
      'os': Platform.operatingSystem
    }));
  }

  void submitPairingCode(String code) {
    if (_channel == null) return;
    addLog('提交验证码');
    _channel!.sink.add(jsonEncode({
      'type': 'verifypairing',
      'device_id': _deviceId,
      'device_name': _deviceName,
      'code': code,
      'os': Platform.operatingSystem
    }));
  }

  Future<void> _clearRemotePairing(String? serverId, String? ip) async {
    if (serverId != null && serverId.isNotEmpty) {
      _tokens.remove(serverId);
    }
    if (ip != null && ip.isNotEmpty) {
      _tokens.remove(ip);
    }
    _pairedDevices.removeWhere((d) =>
        (serverId != null && serverId.isNotEmpty && d.serverId == serverId) ||
        (ip != null && ip.isNotEmpty && d.ip == ip));
    await _saveTokens();
    await _persistPairedDevices();
  }

  Future<void> _saveToken(String key, String token) async {
    _tokens[key] = token;
    await _saveTokens();
  }

  Future<void> _saveTokens() async {
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString('auth_tokens', jsonEncode(_tokens));
  }

  void disconnect() {
    final hadSession = _status != ConnectionStatus.disconnected ||
        _channel != null ||
        _reconnectTimer != null;
    if (!hadSession) return;

    _connectionGeneration++;
    _stopReconnect();
    if (_status == ConnectionStatus.connected) {
      _addSystemMessage('已断开连接');
    }
    _channel?.sink.close();
    _cleanupConnection();
    _status = ConnectionStatus.disconnected;
    _authStatus = AuthStatus.unauthenticated;
    _lastConnectedIp = null;
    _lastConnectedPort = defaultPort;
    _remoteServerName = null;
    _remoteServerId = null;
    _reconnectAttempts = 0;
    notifyListeners();
  }

  void _cleanupConnection() {
    _stopHeartbeat();
    _channel = null;
  }

  void _startHeartbeat() {
    _stopHeartbeat();
    _lastPongAt = DateTime.now();
    _heartbeatTimer =
        Timer.periodic(const Duration(seconds: _heartbeatIntervalSec), (timer) {
      if (_status != ConnectionStatus.connected || _channel == null) return;

      if (_lastPongAt != null &&
          DateTime.now().difference(_lastPongAt!).inSeconds >=
              _heartbeatTimeoutSec) {
        _handleConnectionLost('心跳超时，正在重连...');
        return;
      }

      try {
        _channel!.sink.add(jsonEncode({'type': 'ping'}));
      } catch (e) {
        _handleConnectionLost('心跳失败: $e');
      }
    });
  }

  void _stopHeartbeat() {
    _heartbeatTimer?.cancel();
    _heartbeatTimer = null;
    _foregroundProbeTimer?.cancel();
    _foregroundProbeTimer = null;
  }

  void _scheduleReconnect() {
    if (_reconnectAttempts >= _maxReconnectAttempts) {
      addLog('达到最大重连次数，已停止');
      _status = ConnectionStatus.disconnected;
      _remoteServerName = null;
      _remoteServerId = null;
      _lastConnectedIp = null;
      _lastConnectedPort = defaultPort;
      _authStatus = AuthStatus.unauthenticated;
      notifyListeners();
      return;
    }

    if (_lastConnectedIp == null) return;

    final baseDelay = min(30, 1 << _reconnectAttempts);
    final jitterMs = Random().nextInt(400);
    final delay = Duration(seconds: baseDelay, milliseconds: jitterMs);
    addLog('将在 ${baseDelay}s 后重连...');

    if (_reconnectAttempts == 1 && !_isScanning) {
      unawaited(startDeviceDiscovery());
    }

    _reconnectTimer?.cancel();
    _reconnectTimer = Timer(delay, () {
      if (_lastConnectedIp == null) return;
      _reconnectAttempts++;
      connect(_lastConnectedIp!, port: _lastConnectedPort, isRetry: true);
    });
  }

  void _stopReconnect() {
    if (_reconnectAttempts == 1 && !_isScanning) {
      unawaited(startDeviceDiscovery());
    }

    _reconnectTimer?.cancel();
    _reconnectTimer = null;
  }

  // ==================== 文字发送 ====================

  void sendText() {
    if (_status != ConnectionStatus.connected ||
        _authStatus != AuthStatus.authenticated) {
      if (_authStatus != AuthStatus.authenticated &&
          _status == ConnectionStatus.connected) {
        addLog('等待认证完成...');
      }
      return;
    }

    final text = textController.text;
    if (text.isEmpty) return;

    _sendContent(text, clearInput: true);
  }

  void sendDirectText(String text) {
    if (_status != ConnectionStatus.connected ||
        _authStatus != AuthStatus.authenticated) {
      return;
    }
    if (text.isEmpty) return;

    _sendContent(text, clearInput: false);
  }

  void _sendContent(String text, {required bool clearInput}) {
    final msgId = '${DateTime.now().millisecondsSinceEpoch}_${++_msgSeq}';

    final messageObj = MessageModel(
      id: msgId,
      text: text,
      timestamp: DateTime.now(),
      status: MessageStatus.sending,
    );
    _messages.insert(0, messageObj);
    notifyListeners();

    final message = jsonEncode({
      'type': 'send',
      'content': text,
      'method': _injectionMethod,
      'msg_id': msgId,
    });

    try {
      _channel!.sink.add(message);
      messageObj.status = MessageStatus.sent;

      final preview = text.length > 20 ? '${text.substring(0, 20)}...' : text;
      addLog(clearInput ? '已发送: $preview' : '快捷发送: $preview');
      _addCharCount(text.length);
      if (clearInput) {
        textController.clear();
      }
      notifyListeners();
    } catch (e) {
      messageObj.status = MessageStatus.error;
      addLog('发送失败: $e');
      notifyListeners();
    }
  }

  void clearHistory() async {
    _messages.clear();
    final prefs = await SharedPreferences.getInstance();
    await prefs.remove('send_history');
    notifyListeners();
  }

  // ==================== 快捷短语与统计 ====================

  Future<void> addPhrase(String label, String content) async {
    final phrase = QuickPhrase(
      id: '${DateTime.now().millisecondsSinceEpoch}_${++_msgSeq}',
      label: label,
      content: content,
    );
    _quickPhrases.add(phrase);
    await _savePhrases();
    notifyListeners();
  }

  Future<void> updatePhrase(String id, String label, String content) async {
    final index = _quickPhrases.indexWhere((p) => p.id == id);
    if (index != -1) {
      _quickPhrases[index] = QuickPhrase(
        id: id,
        label: label,
        content: content,
      );
      await _savePhrases();
      notifyListeners();
    }
  }

  Future<void> removePhrase(String id) async {
    _quickPhrases.removeWhere((p) => p.id == id);
    await _savePhrases();
    notifyListeners();
  }

  Future<void> removePhrases(List<String> ids) async {
    _quickPhrases.removeWhere((p) => ids.contains(p.id));
    await _savePhrases();
    notifyListeners();
  }

  Future<void> _savePhrases() async {
    final prefs = await SharedPreferences.getInstance();
    final json = jsonEncode(_quickPhrases.map((p) => p.toJson()).toList());
    await prefs.setString('quick_phrases', json);
  }

  void _addCharCount(int count) async {
    _totalChars += count;
    final todayKey = _getTodayKey();
    if (todayKey != _todayDateKey) {
      _todayDateKey = todayKey;
      _todayChars = 0;
    }
    _todayChars += count;

    final prefs = await SharedPreferences.getInstance();
    await prefs.setInt('total_chars', _totalChars);
    await prefs.setInt('today_chars_$_todayDateKey', _todayChars);
    notifyListeners();
  }

  // ==================== 更新检查 ====================

  Future<void> checkForUpdate({bool silent = false}) async {
    _isCheckingUpdate = true;
    _updateError = null;
    if (!silent) notifyListeners();

    try {
      final info = await UpdateService.checkForUpdate();
      _updateInfo = info;
    } catch (e) {
      _updateError = e.toString();
      if (!silent) {
        addLog('检查更新失败: $e');
      }
      _updateInfo = null;
    }

    _isCheckingUpdate = false;
    notifyListeners();
  }

  Future<void> skipCurrentUpdate() async {
    if (_updateInfo != null && _updateInfo!.available) {
      await UpdateService.skipVersion(_updateInfo!.latestVersion);
      _updateInfo = null;
      notifyListeners();
    }
  }

  void _addSystemMessage(String text) {
    _messages.insert(
      0,
      MessageModel(
        id: 'sys_${DateTime.now().millisecondsSinceEpoch}_${++_msgSeq}',
        text: text,
        timestamp: DateTime.now(),
        isSystem: true,
      ),
    );
    notifyListeners();
  }
}
