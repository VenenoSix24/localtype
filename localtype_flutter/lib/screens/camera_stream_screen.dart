import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import '../providers/local_type_provider.dart';
import '../services/camera_service.dart';

/// 手机摄像头推流（M4）
///
/// 开启后手机持续采集 JPEG 帧并推给电脑，电脑端在「设置 → 手机摄像头预览」
/// 或浏览器 http://127.0.0.1:8766/ 查看画面。
class CameraStreamScreen extends StatefulWidget {
  const CameraStreamScreen({super.key});

  @override
  State<CameraStreamScreen> createState() => _CameraStreamScreenState();
}

class _CameraStreamScreenState extends State<CameraStreamScreen> {
  StreamSubscription<Uint8List>? _subscription;
  CameraService? _camera;
  Uint8List? _latest;
  DateTime _lastPaint = DateTime.fromMillisecondsSinceEpoch(0);
  bool _busy = false;
  String? _error;

  @override
  void initState() {
    super.initState();
    final camera = context.read<LocalTypeProvider>().cameraService;
    _camera = camera;
    _subscription = camera.frames.listen((frame) {
      final now = DateTime.now();
      // 界面限制约 15fps，避免每帧重绘
      if (now.difference(_lastPaint).inMilliseconds < 66) return;
      _lastPaint = now;
      if (!mounted) return;
      setState(() => _latest = frame);
    });
  }

  @override
  void dispose() {
    _subscription?.cancel();
    if (_camera?.isStreaming ?? false) {
      unawaited(_camera!.stop());
    }
    super.dispose();
  }

  Future<void> _toggle(CameraService camera, {bool? front}) async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      if (camera.isStreaming) {
        await camera.stop();
        if (mounted) setState(() => _latest = null);
      } else {
        final ok = await camera.start(front: front ?? camera.front);
        if (!ok && mounted) {
          setState(() => _error = '无法启动摄像头，请检查摄像头权限是否被拒绝');
        }
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _switchCamera(CameraService camera, bool front) async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      if (camera.isStreaming) await camera.stop();
      final ok = await camera.start(front: front);
      if (!ok && mounted) {
        setState(() => _error = '无法启动摄像头，请检查摄像头权限是否被拒绝');
      }
      if (mounted) setState(() => _latest = null);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final provider = Provider.of<LocalTypeProvider>(context);
    final camera = provider.cameraService;
    final connected = provider.status == ConnectionStatus.connected &&
        provider.authStatus == AuthStatus.authenticated;

    return Scaffold(
      appBar: AppBar(
        title: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(Icons.videocam_rounded,
                size: 22, color: theme.colorScheme.primary),
            const SizedBox(width: 8),
            const Text('摄像头推流'),
          ],
        ),
        centerTitle: true,
      ),
      body: ListView(
        padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 16),
        children: [
          ClipRRect(
            borderRadius: BorderRadius.circular(20),
            child: AspectRatio(
              aspectRatio: 4 / 3,
              child: Container(
                color: Colors.black,
                alignment: Alignment.center,
                child: _latest == null
                    ? Column(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Icon(Icons.videocam_off_rounded,
                              size: 42,
                              color: Colors.white.withValues(alpha: 0.4)),
                          const SizedBox(height: 8),
                          Text(
                            camera.isStreaming ? '等待画面…' : '未开始推流',
                            style: const TextStyle(color: Colors.white54),
                          ),
                        ],
                      )
                    : Image.memory(
                        _latest!,
                        gaplessPlayback: true,
                        fit: BoxFit.contain,
                      ),
              ),
            ),
          ),
          const SizedBox(height: 16),
          Container(
            padding: const EdgeInsets.all(16),
            decoration: BoxDecoration(
              color: theme.colorScheme.surfaceContainer,
              borderRadius: BorderRadius.circular(20),
              border: Border.all(
                color: theme.colorScheme.outlineVariant.withValues(alpha: 0.3),
              ),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  camera.isStreaming ? '正在推流' : '未推流',
                  style: theme.textTheme.titleMedium
                      ?.copyWith(fontWeight: FontWeight.bold),
                ),
                const SizedBox(height: 6),
                Text(
                  '已发送 ${camera.sentFrames} 帧 · '
                  '${camera.width}x${camera.height} · '
                  '最近一帧 ${(camera.lastFrameBytes / 1024).toStringAsFixed(0)}KB',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
                if (!connected)
                  Padding(
                    padding: const EdgeInsets.only(top: 8),
                    child: Text(
                      '未连接电脑：画面不会发送到电脑',
                      style: theme.textTheme.bodySmall
                          ?.copyWith(color: theme.colorScheme.error),
                    ),
                  ),
                if (_error != null)
                  Padding(
                    padding: const EdgeInsets.only(top: 8),
                    child: Text(
                      _error!,
                      style: theme.textTheme.bodySmall
                          ?.copyWith(color: theme.colorScheme.error),
                    ),
                  ),
                const SizedBox(height: 14),
                Row(
                  children: [
                    Expanded(
                      child: FilledButton.icon(
                        onPressed: _busy ? null : () => _toggle(camera),
                        icon: Icon(camera.isStreaming
                            ? Icons.stop_rounded
                            : Icons.play_arrow_rounded),
                        label: Text(_busy
                            ? '处理中…'
                            : camera.isStreaming
                                ? '停止推流'
                                : '开始推流'),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                Row(
                  children: [
                    Expanded(
                      child: OutlinedButton(
                        onPressed: _busy || (camera.isStreaming && !camera.front)
                            ? null
                            : () => _switchCamera(camera, true),
                        child: const Text('前置摄像头'),
                      ),
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: OutlinedButton(
                        onPressed: _busy || (camera.isStreaming && camera.front)
                            ? null
                            : () => _switchCamera(camera, false),
                        child: const Text('后置摄像头'),
                      ),
                    ),
                  ],
                ),
              ],
            ),
          ),
          const SizedBox(height: 16),
          Text(
            '说明：\n'
            '1. 电脑端在「设置 → 手机摄像头预览」点「显示画面」，或打开浏览器访问 '
            'http://127.0.0.1:8766/ 查看实时画面。\n'
            '2. 当前为应用内预览；把手机作为系统摄像头（供微信/钉钉等使用）需要额外安装'
            '虚拟摄像头驱动，后续版本提供。\n'
            '3. 推流期间请保持本页面在前台，锁屏或切到后台会被系统暂停。',
            style: theme.textTheme.bodySmall?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
              height: 1.6,
            ),
          ),
          const SizedBox(height: 32),
        ],
      ),
    );
  }
}
