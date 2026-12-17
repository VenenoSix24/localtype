import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:provider/provider.dart';

import '../providers/local_type_provider.dart';

class ConnectionScreen extends StatefulWidget {
  const ConnectionScreen({super.key});

  @override
  State<ConnectionScreen> createState() => _ConnectionScreenState();
}

class _ConnectionScreenState extends State<ConnectionScreen>
    with SingleTickerProviderStateMixin {
  late AnimationController _rotationController;

  @override
  void initState() {
    super.initState();
    _rotationController = AnimationController(
      vsync: this,
      duration: const Duration(seconds: 1),
    );
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      _startScan();
    });
  }

  @override
  void dispose() {
    _rotationController.dispose();
    super.dispose();
  }

  void _startScan() {
    final provider = Provider.of<LocalTypeProvider>(context, listen: false);
    if (!provider.isScanning) {
      provider.startDeviceDiscovery();
    }
  }

  bool _isSameDevice(DiscoveredDevice a, DiscoveredDevice b) {
    if (a.serverId != null &&
        a.serverId!.isNotEmpty &&
        b.serverId != null &&
        b.serverId!.isNotEmpty) {
      return a.serverId == b.serverId;
    }
    return a.ip == b.ip && a.port == b.port;
  }

  bool _isDeviceConnected(LocalTypeProvider provider, DiscoveredDevice device) {
    if (provider.status != ConnectionStatus.connected) return false;
    if (device.serverId != null &&
        device.serverId!.isNotEmpty &&
        provider.remoteServerId != null &&
        provider.remoteServerId!.isNotEmpty) {
      return device.serverId == provider.remoteServerId;
    }
    return provider.connectedIp == device.ip &&
        provider.connectedPort == device.port;
  }

  @override
  Widget build(BuildContext context) {
    final provider = Provider.of<LocalTypeProvider>(context);
    final theme = Theme.of(context);
    final isConnected = provider.status == ConnectionStatus.connected &&
        provider.authStatus == AuthStatus.authenticated;

    return Scaffold(
      appBar: AppBar(
        title: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(Icons.sensors_rounded,
                size: 22, color: theme.colorScheme.primary),
            const SizedBox(width: 8),
            const Text('连接'),
          ],
        ),
      ),
      body: CustomScrollView(
        slivers: [
          SliverToBoxAdapter(
            child: _buildStatusPanel(provider, theme, isConnected),
          ),
          SliverToBoxAdapter(
            child: Padding(
              padding: const EdgeInsets.fromLTRB(20, 24, 20, 8),
              child: Row(
                children: [
                  Text(
                    '附近设备',
                    style: theme.textTheme.titleMedium
                        ?.copyWith(fontWeight: FontWeight.bold),
                  ),
                  const SizedBox(width: 8),
                  if (provider.isScanning)
                    Text(
                      '正在搜索...',
                      style: theme.textTheme.labelSmall
                          ?.copyWith(color: theme.colorScheme.primary),
                    ),
                  const Spacer(),
                  IconButton(
                    iconSize: 20,
                    visualDensity: VisualDensity.compact,
                    icon: AnimatedBuilder(
                      animation: _rotationController,
                      builder: (context, child) {
                        if (provider.isScanning &&
                            !_rotationController.isAnimating) {
                          _rotationController.repeat();
                        } else if (!provider.isScanning &&
                            _rotationController.isAnimating) {
                          _rotationController.stop();
                        }
                        return RotationTransition(
                          turns: _rotationController,
                          child: const Icon(Icons.sync_rounded),
                        );
                      },
                    ),
                    onPressed: _startScan,
                    tooltip: '重新扫描',
                  ),
                ],
              ),
            ),
          ),
          ..._buildDeviceSlivers(provider, theme),
          SliverToBoxAdapter(
            child: Padding(
              padding: const EdgeInsets.only(top: 12, bottom: 40),
              child: Center(
                child: TextButton(
                  onPressed: () => _showManualInputDialog(context, provider),
                  child: Text(
                    '手动连接（#编号 / IP）',
                    style: theme.textTheme.labelMedium?.copyWith(
                      color: theme.colorScheme.primary.withValues(alpha: 0.6),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildStatusPanel(
      LocalTypeProvider provider, ThemeData theme, bool isConnected) {
    final statusColor = isConnected ? Colors.green : Colors.orange;
    String statusText = isConnected ? '已连接' : '尚未连接';
    if (provider.status == ConnectionStatus.connecting) {
      statusText = provider.reconnectAttempts > 0
          ? '自动重连中 (${provider.reconnectAttempts}/5)'
          : '正在连接...';
    } else if (provider.status == ConnectionStatus.error) {
      statusText = '连接失败，准备重连...';
    } else if (provider.status == ConnectionStatus.connected &&
        provider.authStatus == AuthStatus.pairingRequired) {
      statusText = '等待配对...';
    }

    final showActionBtn = provider.status != ConnectionStatus.disconnected;

    return Padding(
      padding: const EdgeInsets.all(20),
      child: Container(
        padding: const EdgeInsets.all(20),
        decoration: BoxDecoration(
          color: theme.colorScheme.surfaceContainer,
          borderRadius: BorderRadius.circular(32),
          border: Border.all(
              color: theme.colorScheme.outlineVariant.withValues(alpha: 0.2)),
        ),
        child: Column(
          children: [
            Row(
              children: [
                Container(
                  width: 12,
                  height: 12,
                  decoration: BoxDecoration(
                      color: statusColor,
                      shape: BoxShape.circle,
                      boxShadow: [
                        if (isConnected ||
                            provider.status == ConnectionStatus.connecting)
                          BoxShadow(
                              color: statusColor.withValues(alpha: 0.4),
                              blurRadius: 8,
                              spreadRadius: 2)
                      ]),
                ),
                const SizedBox(width: 12),
                Text(
                  statusText,
                  style: theme.textTheme.titleSmall?.copyWith(
                      fontWeight: FontWeight.bold, color: statusColor),
                ),
                const Spacer(),
                if (showActionBtn)
                  TextButton(
                    onPressed: provider.disconnect,
                    style: TextButton.styleFrom(
                      padding: const EdgeInsets.symmetric(
                          horizontal: 12, vertical: 0),
                      minimumSize: Size.zero,
                      foregroundColor: theme.colorScheme.error,
                    ),
                    child: Text(
                        provider.status == ConnectionStatus.connecting ||
                                provider.status == ConnectionStatus.error
                            ? '取消'
                            : '断开连接',
                        style: const TextStyle(fontSize: 12)),
                  ),
              ],
            ),
            const SizedBox(height: 20),
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceAround,
              children: [
                _buildStatusItem(theme, Icons.wifi_rounded, '对方地址',
                    provider.connectedAddress ?? '未检测'),
                _buildStatusItem(theme, Icons.computer_rounded, '对方名称',
                    provider.remoteServerName ?? '无'),
              ],
            ),
            if (isConnected) ...[
              const SizedBox(height: 20),
              Container(
                width: double.infinity,
                padding: const EdgeInsets.all(12),
                decoration: BoxDecoration(
                  color: theme.colorScheme.surfaceContainerHighest
                      .withValues(alpha: 0.5),
                  borderRadius: BorderRadius.circular(16),
                ),
                child: Row(
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: [
                    Icon(Icons.bolt_rounded,
                        size: 16, color: theme.colorScheme.primary),
                    const SizedBox(width: 8),
                    Text(
                      '输入通道已就绪',
                      style: theme.textTheme.labelMedium?.copyWith(
                          color: theme.colorScheme.primary,
                          fontWeight: FontWeight.bold),
                    ),
                  ],
                ),
              ),
            ]
          ],
        ),
      ),
    );
  }

  Widget _buildStatusItem(
      ThemeData theme, IconData icon, String label, String value) {
    return Column(
      children: [
        Icon(icon, size: 20, color: theme.colorScheme.onSurfaceVariant),
        const SizedBox(height: 4),
        Text(label,
            style: theme.textTheme.labelSmall
                ?.copyWith(color: theme.colorScheme.onSurfaceVariant)),
        const SizedBox(height: 2),
        Text(value,
            style: theme.textTheme.bodyMedium?.copyWith(
                fontWeight: FontWeight.bold, fontFamily: 'monospace')),
      ],
    );
  }

  List<Widget> _buildDeviceSlivers(
      LocalTypeProvider provider, ThemeData theme) {
    final discovered = provider.discoveredDevices;
    final paired = provider.pairedDevices;

    final pairedItems = paired.map((p) {
      final onlineMatch = discovered.where((d) => _isSameDevice(d, p)).toList();
      if (onlineMatch.isNotEmpty) {
        final online = onlineMatch.first;
        return p.copyWith(
          ip: online.ip,
          port: online.port,
          name: online.name,
          os: online.os ?? p.os,
          serverId: online.serverId ?? p.serverId,
          discoveredAt: online.discoveredAt,
        );
      }
      return p;
    }).toList();

    final unpairedNearbyItems = discovered
        .where((d) => !paired.any((p) => _isSameDevice(d, p)))
        .toList();

    void sortDevices(List<DiscoveredDevice> list) {
      list.sort((a, b) {
        final aConnected = _isDeviceConnected(provider, a);
        final bConnected = _isDeviceConnected(provider, b);
        if (aConnected && !bConnected) return -1;
        if (!aConnected && bConnected) return 1;
        final aOnline = discovered.any((d) => _isSameDevice(d, a));
        final bOnline = discovered.any((d) => _isSameDevice(d, b));
        if (aOnline && !bOnline) return -1;
        if (!aOnline && bOnline) return 1;
        return 0;
      });
    }

    sortDevices(pairedItems);
    sortDevices(unpairedNearbyItems);

    if (pairedItems.isEmpty &&
        unpairedNearbyItems.isEmpty &&
        !provider.isScanning) {
      return [
        SliverFillRemaining(
          hasScrollBody: false,
          child: Center(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(Icons.portable_wifi_off_rounded,
                    size: 64, color: theme.colorScheme.outlineVariant),
                const SizedBox(height: 16),
                Text('未发现可用设备',
                    style: theme.textTheme.bodyLarge
                        ?.copyWith(color: theme.colorScheme.onSurfaceVariant)),
                const SizedBox(height: 8),
                Text('请确保电脑端已启动并在同一 Wi-Fi',
                    style: theme.textTheme.bodySmall
                        ?.copyWith(color: theme.colorScheme.onSurfaceVariant)),
                const SizedBox(height: 24),
                OutlinedButton.icon(
                  onPressed: () => _showManualInputDialog(context, provider),
                  icon: const Icon(Icons.keyboard_rounded, size: 18),
                  label: const Text('手动连接（#编号 / IP）'),
                ),
              ],
            ),
          ),
        )
      ];
    }

    final List<Widget> slivers = [];

    if (pairedItems.isNotEmpty) {
      slivers.add(_buildListHeader(theme, '已配对设备', Icons.bookmark_rounded));
      slivers.add(
        SliverPadding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          sliver: SliverList(
            delegate: SliverChildBuilderDelegate(
              (context, index) {
                final device = pairedItems[index];
                final isOnline =
                    discovered.any((d) => _isSameDevice(d, device)) ||
                        _isDeviceConnected(provider, device);
                return _buildDeviceItem(
                    context, provider, theme, device, isOnline, true);
              },
              childCount: pairedItems.length,
            ),
          ),
        ),
      );
    }

    if (unpairedNearbyItems.isNotEmpty) {
      slivers.add(_buildListHeader(theme, '扫描到的新设备', Icons.radar_rounded));
      slivers.add(
        SliverPadding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          sliver: SliverList(
            delegate: SliverChildBuilderDelegate(
              (context, index) {
                final device = unpairedNearbyItems[index];
                return _buildDeviceItem(
                    context, provider, theme, device, true, false);
              },
              childCount: unpairedNearbyItems.length,
            ),
          ),
        ),
      );
    }

    return slivers;
  }

  Widget _buildListHeader(ThemeData theme, String title, IconData icon) {
    return SliverToBoxAdapter(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(20, 24, 20, 12),
        child: Row(
          children: [
            Icon(icon,
                size: 16,
                color: theme.colorScheme.primary.withValues(alpha: 0.7)),
            const SizedBox(width: 8),
            Text(
              title,
              style: theme.textTheme.labelMedium?.copyWith(
                fontWeight: FontWeight.bold,
                color: theme.colorScheme.primary.withValues(alpha: 0.8),
                letterSpacing: 0.5,
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildDeviceItem(
    BuildContext context,
    LocalTypeProvider provider,
    ThemeData theme,
    DiscoveredDevice device,
    bool isOnline,
    bool isSaved,
  ) {
    final isCurrent = _isDeviceConnected(provider, device);

    return Padding(
      padding: const EdgeInsets.only(bottom: 12),
      child: Container(
        decoration: BoxDecoration(
          color: theme.colorScheme.surfaceContainer,
          borderRadius: BorderRadius.circular(28),
          border: Border.all(
            color: theme.colorScheme.outlineVariant.withValues(alpha: 0.2),
          ),
        ),
        child: Material(
          color: Colors.transparent,
          borderRadius: BorderRadius.circular(28),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            onTap: () {
              HapticFeedback.lightImpact();
              if (isOnline) {
                provider.connect(device.ip, port: device.port);
              } else {
                ScaffoldMessenger.of(context).showSnackBar(
                  SnackBar(
                    content: Text('设备 "${device.displayName}" 目前不在线'),
                    behavior: SnackBarBehavior.floating,
                  ),
                );
              }
            },
            onLongPress: isSaved
                ? () {
                    HapticFeedback.mediumImpact();
                    _showUnpairDialog(context, provider, device);
                  }
                : null,
            borderRadius: BorderRadius.circular(28),
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Row(
                children: [
                  Container(
                    width: 56,
                    height: 56,
                    decoration: BoxDecoration(
                      color: isOnline
                          ? theme.colorScheme.primaryContainer
                              .withValues(alpha: 0.7)
                          : theme.colorScheme.surfaceContainerHighest
                              .withValues(alpha: 0.5),
                      borderRadius: BorderRadius.circular(18),
                    ),
                    child: Icon(
                      Icons.desktop_windows_rounded,
                      color: isOnline
                          ? theme.colorScheme.primary
                          : theme.colorScheme.onSurfaceVariant,
                      size: 28,
                    ),
                  ),
                  const SizedBox(width: 16),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Row(
                          children: [
                            Flexible(
                              child: Text(
                                device.displayName,
                                style: theme.textTheme.titleMedium?.copyWith(
                                  fontWeight: FontWeight.bold,
                                  letterSpacing: -0.2,
                                ),
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                              ),
                            ),
                            if (isOnline) ...[
                              const SizedBox(width: 8),
                              Container(
                                width: 8,
                                height: 8,
                                decoration: const BoxDecoration(
                                  color: Colors.green,
                                  shape: BoxShape.circle,
                                ),
                              ),
                            ],
                          ],
                        ),
                        const SizedBox(height: 4),
                        Wrap(
                          spacing: 6,
                          runSpacing: 4,
                          children: [
                            _buildTag(
                                theme,
                                device.addressLabel,
                                theme.colorScheme.onSurfaceVariant
                                    .withValues(alpha: 0.6)),
                            if (device.os != null && device.os!.isNotEmpty)
                              _buildTag(
                                  theme,
                                  device.os!.toUpperCase(),
                                  theme.colorScheme.primary
                                      .withValues(alpha: 0.8)),
                          ],
                        ),
                      ],
                    ),
                  ),
                  Column(
                    mainAxisAlignment: MainAxisAlignment.center,
                    children: [
                      if (isSaved)
                        IconButton(
                          icon: Icon(
                            Icons.link_off_rounded,
                            color: theme.colorScheme.outline,
                            size: 20,
                          ),
                          tooltip: '取消配对',
                          onPressed: () =>
                              _showUnpairDialog(context, provider, device),
                        ),
                      if (isCurrent)
                        const Icon(Icons.link_rounded,
                            color: Colors.green, size: 20),
                    ],
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  void _showUnpairDialog(
    BuildContext context,
    LocalTypeProvider provider,
    DiscoveredDevice device,
  ) {
    showDialog<void>(
      context: context,
      builder: (ctx) {
        final dialogTheme = Theme.of(ctx);
        return AlertDialog(
          title: const Text('取消配对'),
          content: Text('取消与 "${device.displayName}" 的配对？'),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(ctx),
              child: const Text('取消'),
            ),
            FilledButton(
              onPressed: () {
                Navigator.pop(ctx);
                provider.unpairDevice(device.ip, serverId: device.serverId);
              },
              style: FilledButton.styleFrom(
                backgroundColor: dialogTheme.colorScheme.error,
                foregroundColor: dialogTheme.colorScheme.onError,
              ),
              child: const Text('确认取消'),
            ),
          ],
        );
      },
    );
  }

  void _showManualInputDialog(
      BuildContext context, LocalTypeProvider provider) {
    showDialog<void>(
      context: context,
      builder: (_) => _ManualConnectDialog(provider: provider),
    );
  }

  Widget _buildTag(ThemeData theme, String label, Color color) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.1),
        borderRadius: BorderRadius.circular(6),
        border: Border.all(color: color.withValues(alpha: 0.3), width: 0.5),
      ),
      child: Text(
        label,
        style:
            TextStyle(color: color, fontSize: 10, fontWeight: FontWeight.bold),
      ),
    );
  }
}

class _ManualConnectDialog extends StatefulWidget {
  final LocalTypeProvider provider;

  const _ManualConnectDialog({required this.provider});

  @override
  State<_ManualConnectDialog> createState() => _ManualConnectDialogState();
}

class _ManualConnectDialogState extends State<_ManualConnectDialog> {
  final TextEditingController _ipController = TextEditingController();
  final TextEditingController _portController = TextEditingController();
  String? _subnetPrefix;
  String? _errorText;

  @override
  void initState() {
    super.initState();
    widget.provider.detectLocalSubnet().then((prefix) {
      if (!mounted) return;
      setState(() => _subnetPrefix = prefix);
    });
  }

  @override
  void dispose() {
    _ipController.dispose();
    _portController.dispose();
    super.dispose();
  }

  void _connect() {
    final portText = _portController.text.trim();
    int fallbackPort = LocalTypeProvider.defaultPort;
    if (portText.isNotEmpty) {
      final parsedPort = int.tryParse(portText);
      if (parsedPort == null || parsedPort < 1024 || parsedPort > 65535) {
        setState(() => _errorText = '端口号需在 1024 到 65535 之间');
        return;
      }
      fallbackPort = parsedPort;
    }

    final rawInput = _ipController.text.trim();
    final parsed = LocalTypeProvider.parseAddressOrCode(
      rawInput,
      subnetPrefix: _subnetPrefix,
      fallbackPort: fallbackPort,
    );
    if (parsed == null) {
      if (LocalTypeProvider.isQuickCodeInput(rawInput) &&
          _subnetPrefix == null) {
        setState(() => _errorText = '未检测到局域网网段，请输入完整 IP 地址');
      } else if (LocalTypeProvider.isQuickCodeInput(rawInput)) {
        setState(() => _errorText = '编号需在 0 到 255 之间');
      } else {
        setState(() => _errorText = '请输入有效的 #编号 或 IP 地址');
      }
      return;
    }

    Navigator.pop(context);
    widget.provider.connect(parsed.ip, port: parsed.port);
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: const Text('手动连接'),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          TextField(
            controller: _ipController,
            autofocus: true,
            onChanged: (_) {
              if (_errorText != null) setState(() => _errorText = null);
            },
            decoration: InputDecoration(
              labelText: '#编号 或 IP 地址',
              hintText: _subnetPrefix != null
                  ? '如 101 或 ${_subnetPrefix}101'
                  : '如 192.168.1.101',
              helperText: _subnetPrefix != null
                  ? '当前网段 ${_subnetPrefix}x，可直接输入编号'
                  : null,
              border: const OutlineInputBorder(),
            ),
            keyboardType: TextInputType.url,
          ),
          const SizedBox(height: 12),
          TextField(
            controller: _portController,
            onChanged: (_) {
              if (_errorText != null) setState(() => _errorText = null);
            },
            decoration: const InputDecoration(
              labelText: '端口（可选）',
              hintText: '默认 8765',
              border: OutlineInputBorder(),
            ),
            keyboardType: TextInputType.number,
            inputFormatters: [FilteringTextInputFormatter.digitsOnly],
          ),
          if (_errorText != null) ...[
            const SizedBox(height: 8),
            Align(
              alignment: Alignment.centerLeft,
              child: Text(
                _errorText!,
                style: TextStyle(
                  color: Theme.of(context).colorScheme.error,
                  fontSize: 12,
                ),
              ),
            ),
          ],
        ],
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: const Text('取消'),
        ),
        FilledButton(
          onPressed: _connect,
          child: const Text('连接'),
        ),
      ],
    );
  }
}
