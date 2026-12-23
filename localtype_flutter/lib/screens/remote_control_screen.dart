import 'dart:async';

import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import '../providers/local_type_provider.dart';
import '../services/remote_screen_service.dart';
import '../services/screen_cast_service.dart';

/// 远程控制（M5）
///
/// - 查看电脑屏幕并用触摸操作电脑（单击=左键、长按=右键、拖动=移动、双指=滚轮）
/// - 电脑电源（睡眠/休眠/锁屏）与系统音量
/// - 手机投屏到电脑（MediaProjection → 电脑 8766/phone 预览）
class RemoteControlScreen extends StatefulWidget {
  const RemoteControlScreen({super.key});

  @override
  State<RemoteControlScreen> createState() => _RemoteControlScreenState();
}

class _RemoteControlScreenState extends State<RemoteControlScreen> {
  DateTime _lastMove = DateTime.fromMillisecondsSinceEpoch(0);
  double _scrollAccum = 0;
  bool _busy = false;
  bool _castBusy = false;
  String? _error;

  double _volume = 50;
  bool _muted = false;

  LocalTypeProvider? _provider;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _provider = context.read<LocalTypeProvider>();
  }

  @override
  void dispose() {
    // 离开页面时停止拉流（投屏由用户显式停止，避免误关）
    final remote = _provider?.remoteScreenService;
    if (remote != null && remote.active) {
      remote.requestStop();
    }
    super.dispose();
  }

  Future<void> _toggleScreen(RemoteScreenService remote) async {
    if (_busy) return;
    setState(() => _busy = true);
    try {
      if (remote.active) {
        remote.requestStop();
        setState(() => _error = null);
      } else {
        remote.requestStart(fps: 10, width: 1280);
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _toggleCast(ScreenCastService cast) async {
    if (_castBusy) return;
    setState(() {
      _castBusy = true;
      _error = null;
    });
    try {
      if (cast.isCasting) {
        await cast.stop();
      } else {
        final ok = await cast.start();
        if (!ok && mounted) {
          setState(() => _error = '未授权录屏或启动失败');
        }
      }
    } finally {
      if (mounted) setState(() => _castBusy = false);
    }
  }

  Future<void> _confirmPower(RemoteScreenService remote, String action, String label) async {
    var countdown = 3;
    Timer? timer;
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return StatefulBuilder(builder: (ctx, setDialogState) {
          timer ??= Timer.periodic(const Duration(seconds: 1), (t) {
            if (!ctx.mounted) {
              t.cancel();
              return;
            }
            setDialogState(() {
              if (countdown > 0) countdown--;
            });
            if (countdown <= 0) t.cancel();
          });
          return AlertDialog(
            title: Text('$label电脑'),
            content: Text(
              action == 'lock'
                  ? '将立即锁定电脑屏幕。'
                  : '电脑将进入$label状态，未保存的工作可能丢失。\n\n${countdown > 0 ? '${countdown}s 后可确认' : '现在可以确认'}',
            ),
            actions: [
              TextButton(
                onPressed: () {
                  timer?.cancel();
                  Navigator.of(dialogContext).pop(false);
                },
                child: const Text('取消'),
              ),
              FilledButton(
                onPressed: countdown > 0
                    ? null
                    : () {
                        timer?.cancel();
                        Navigator.of(dialogContext).pop(true);
                      },
                child: const Text('确认'),
              ),
            ],
          );
        });
      },
    );
    timer?.cancel();
    if (confirmed == true) {
      remote.sendPower(action);
    }
  }

  void _sendMove(RemoteScreenService remote, double x, double y) {
    final now = DateTime.now();
    if (now.difference(_lastMove).inMilliseconds < 30) return;
    _lastMove = now;
    remote.sendInput(kind: 'move', x: x, y: y);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final provider = Provider.of<LocalTypeProvider>(context);
    final remote = provider.remoteScreenService;
    final cast = provider.screenCastService;
    final connected = provider.status == ConnectionStatus.connected &&
        provider.authStatus == AuthStatus.authenticated;

    return Scaffold(
      appBar: AppBar(
        title: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(Icons.desktop_windows_rounded,
                size: 22, color: theme.colorScheme.primary),
            const SizedBox(width: 8),
            const Text('远程控制'),
          ],
        ),
        centerTitle: true,
      ),
      body: ListView(
        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
        children: [
          if (!connected)
            Padding(
              padding: const EdgeInsets.only(bottom: 8),
              child: Text(
                '未连接电脑：请先在「设备与连接」完成连接认证',
                style: theme.textTheme.bodySmall
                    ?.copyWith(color: theme.colorScheme.error),
              ),
            ),
          _card(
            theme,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Icon(Icons.screen_share_rounded,
                        size: 20, color: theme.colorScheme.primary),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        remote.active ? '正在查看电脑屏幕' : '查看电脑屏幕',
                        style: theme.textTheme.titleMedium
                            ?.copyWith(fontWeight: FontWeight.bold),
                      ),
                    ),
                    FilledButton.icon(
                      onPressed: connected && !_busy
                          ? () => _toggleScreen(remote)
                          : null,
                      icon: Icon(remote.active
                          ? Icons.stop_rounded
                          : Icons.play_arrow_rounded),
                      label: Text(remote.active ? '停止' : '开始'),
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                _screenView(theme, remote),
                const SizedBox(height: 8),
                Text(
                  remote.active
                      ? '${remote.width}x${remote.height} · 已收 ${remote.frames} 帧 · '
                          '最近 ${(remote.lastFrameBytes / 1024).toStringAsFixed(0)}KB'
                      : '竖屏观看时建议横屏或双指缩放查看细节',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
                if (remote.error != null) _errorText(theme, remote.error!),
                if (_error != null) _errorText(theme, _error!),
                const SizedBox(height: 10),
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    _keyChip(remote, 'Esc', 'escape'),
                    _keyChip(remote, 'Enter', 'enter'),
                    _keyChip(remote, 'Tab', 'tab'),
                    _keyChip(remote, 'Backspace', 'backspace'),
                    _keyChip(remote, 'Win', 'meta', mods: []),
                    _keyChip(remote, 'Ctrl+Z', 'z', mods: ['ctrl']),
                    _keyChip(remote, 'Alt+Tab', 'tab', mods: ['alt']),
                    _keyChip(remote, 'F5', 'f5'),
                  ],
                ),
                const SizedBox(height: 8),
                Text(
                  '手势：单击=左键，长按=右键，拖动=移动光标，双指上下=滚轮。',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 14),
          _card(
            theme,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Icon(Icons.volume_up_rounded,
                        size: 20, color: theme.colorScheme.primary),
                    const SizedBox(width: 8),
                    Text(
                      '电脑音量',
                      style: theme.textTheme.titleMedium
                          ?.copyWith(fontWeight: FontWeight.bold),
                    ),
                    const Spacer(),
                    Text('${_volume.round()}%',
                        style: theme.textTheme.bodySmall),
                  ],
                ),
                Row(
                  children: [
                    IconButton(
                      onPressed: !connected
                          ? null
                          : () {
                              setState(() => _muted = !_muted);
                              remote.setVolume(_volume, mute: _muted);
                            },
                      icon: Icon(_muted
                          ? Icons.volume_off_rounded
                          : Icons.volume_up_rounded),
                    ),
                    Expanded(
                      child: Slider(
                        value: _volume,
                        min: 0,
                        max: 100,
                        divisions: 20,
                        label: '${_volume.round()}%',
                        onChanged: connected
                            ? (v) => setState(() => _volume = v)
                            : null,
                        onChangeEnd: connected
                            ? (v) => remote.setVolume(v, mute: _muted)
                            : null,
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 4),
                Row(
                  children: [
                    Expanded(
                      child: OutlinedButton.icon(
                        onPressed: connected
                            ? () => _confirmPower(remote, 'sleep', '睡眠')
                            : null,
                        icon: const Icon(Icons.nightlight_round, size: 18),
                        label: const Text('睡眠'),
                      ),
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: OutlinedButton.icon(
                        onPressed: connected
                            ? () => _confirmPower(remote, 'hibernate', '休眠')
                            : null,
                        icon: const Icon(Icons.bedtime_rounded, size: 18),
                        label: const Text('休眠'),
                      ),
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: OutlinedButton.icon(
                        onPressed: connected
                            ? () => _confirmPower(remote, 'lock', '锁定')
                            : null,
                        icon: const Icon(Icons.lock_rounded, size: 18),
                        label: const Text('锁屏'),
                      ),
                    ),
                  ],
                ),
              ],
            ),
          ),
          const SizedBox(height: 14),
          _card(
            theme,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Icon(Icons.cast_rounded,
                        size: 20, color: theme.colorScheme.primary),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        '手机投屏到电脑',
                        style: theme.textTheme.titleMedium
                            ?.copyWith(fontWeight: FontWeight.bold),
                      ),
                    ),
                    FilledButton.icon(
                      onPressed: connected && !_castBusy
                          ? () => _toggleCast(cast)
                          : null,
                      icon: Icon(cast.isCasting
                          ? Icons.stop_rounded
                          : Icons.play_arrow_rounded),
                      label: Text(_castBusy
                          ? '…'
                          : cast.isCasting
                              ? '停止'
                              : '开始'),
                    ),
                  ],
                ),
                const SizedBox(height: 8),
                Text(
                  cast.isCasting
                      ? '正在投屏 · 已发送 ${cast.sentFrames} 帧 · '
                          '最近一帧 ${(cast.lastFrameBytes / 1024).toStringAsFixed(0)}KB'
                      : '开始后系统会询问录屏权限；电脑端在「设置 → 手机投屏预览」查看',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
                const SizedBox(height: 6),
                Text(
                  '提示：投屏期间保持本 App 在前台；亮度/分辨率越高，占用带宽越大。',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 24),
        ],
      ),
    );
  }

  Widget _screenView(ThemeData theme, RemoteScreenService remote) {
    final ratio = remote.height > 0 ? remote.width / remote.height : 16 / 9;
    return ClipRRect(
      borderRadius: BorderRadius.circular(16),
      child: AspectRatio(
        aspectRatio: ratio.clamp(0.4, 3.0),
        child: Container(
          color: Colors.black,
          child: LayoutBuilder(builder: (context, constraints) {
            final w = constraints.maxWidth;
            final h = constraints.maxHeight;
            double nx(Offset p) => (p.dx / w).clamp(0.0, 1.0);
            double ny(Offset p) => (p.dy / h).clamp(0.0, 1.0);

            return GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTapUp: (d) {
                if (!remote.active) return;
                remote.sendInput(
                  kind: 'tap',
                  x: nx(d.localPosition),
                  y: ny(d.localPosition),
                  button: 'left',
                );
              },
              onLongPressStart: (d) {
                if (!remote.active) return;
                remote.sendInput(
                  kind: 'tap',
                  x: nx(d.localPosition),
                  y: ny(d.localPosition),
                  button: 'right',
                );
              },
              onScaleStart: (_) {
                _scrollAccum = 0;
              },
              onScaleUpdate: (d) {
                if (!remote.active) return;
                if (d.pointerCount >= 2) {
                  _scrollAccum += d.focalPointDelta.dy;
                  if (_scrollAccum.abs() >= 20) {
                    remote.sendInput(
                      kind: 'scroll',
                      dy: -(_scrollAccum / 20).roundToDouble(),
                    );
                    _scrollAccum = 0;
                  }
                } else {
                  _sendMove(remote, nx(d.localFocalPoint), ny(d.localFocalPoint));
                }
              },
              child: remote.latest == null
                  ? Center(
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Icon(Icons.desktop_access_disabled_rounded,
                              size: 40,
                              color: Colors.white.withValues(alpha: 0.4)),
                          const SizedBox(height: 8),
                          Text(
                            remote.active ? '等待画面…' : '未开始',
                            style: const TextStyle(color: Colors.white54),
                          ),
                        ],
                      ),
                    )
                  : Image.memory(
                      remote.latest!,
                      gaplessPlayback: true,
                      fit: BoxFit.contain,
                      filterQuality: FilterQuality.low,
                    ),
            );
          }),
        ),
      ),
    );
  }

  Widget _keyChip(RemoteScreenService remote,
      String label, String key, {List<String> mods = const []}) {
    return ActionChip(
      label: Text(label, style: const TextStyle(fontSize: 11)),
      onPressed: remote.active
          ? () => remote.sendInput(kind: 'key', key: key, mods: mods)
          : null,
      visualDensity: VisualDensity.compact,
    );
  }

  Widget _errorText(ThemeData theme, String message) {
    return Padding(
      padding: const EdgeInsets.only(top: 6),
      child: Text(
        message,
        style: theme.textTheme.bodySmall
            ?.copyWith(color: theme.colorScheme.error),
      ),
    );
  }

  Widget _card(ThemeData theme, {required Widget child}) {
    return Container(
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        color: theme.colorScheme.surfaceContainer,
        borderRadius: BorderRadius.circular(20),
        border: Border.all(
          color: theme.colorScheme.outlineVariant.withValues(alpha: 0.3),
        ),
      ),
      child: child,
    );
  }
}
