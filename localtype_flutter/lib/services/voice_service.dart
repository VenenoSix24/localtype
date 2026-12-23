import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:record/record.dart';

/// 手机端语音采集：接收电脑 startmic/stopmic，回传二进制音频帧。
class VoiceService {
  static const _channel = MethodChannel('localtype/voice');
  static const int _sampleRate = 16000;
  static const int _headerLength = 16;

  final AudioRecorder _recorder = AudioRecorder();
  StreamSubscription<Uint8List>? _subscription;
  int? _requestId;

  /// 发送二进制帧（由 provider 注入 WebSocket 发送逻辑）
  void Function(Uint8List frame)? onFrame;

  /// 发送 JSON 事件（micstarted/micstopped/micerror）
  void Function(Map<String, dynamic> message)? onEvent;

  bool get isRecording => _subscription != null;

  /// 申请/检查麦克风权限（Android 会弹出系统授权框）
  Future<bool> ensurePermission() async {
    try {
      return await _recorder.hasPermission();
    } catch (_) {
      return false;
    }
  }

  /// 启动前台服务（保持后台录音能力）
  Future<void> startForegroundService() async {
    try {
      await _channel.invokeMethod('startService');
    } catch (_) {}
  }

  Future<void> stopForegroundService() async {
    try {
      await _channel.invokeMethod('stopService');
    } catch (_) {}
  }

  /// 静默检查麦克风权限（不弹系统授权框）
  Future<bool> hasPermissionSilent() async {
    try {
      return (await _channel.invokeMethod<bool>('hasMicPermission')) ?? false;
    } catch (_) {
      return false;
    }
  }

  /// 通知栏显示「电脑正在使用麦克风」
  Future<void> setMicActive(bool active) async {
    try {
      await _channel.invokeMethod('micActive', active);
    } catch (_) {}
  }

  /// 开始录音并回传
  Future<void> start(int requestId) async {
    if (_subscription != null) {
      await stop(silent: true);
    }

    if (!await _recorder.hasPermission()) {
      onEvent?.call({
        'type': 'micerror',
        'request_id': requestId,
        'message': '未获得麦克风权限',
      });
      return;
    }

    try {
      final stream = await _recorder.startStream(const RecordConfig(
        encoder: AudioEncoder.pcm16bits,
        sampleRate: _sampleRate,
        numChannels: 1,
        autoGain: true,
        echoCancel: true,
        noiseSuppress: true,
      ));

      _requestId = requestId;
      onEvent?.call({'type': 'micstarted', 'request_id': requestId});

      _subscription = stream.listen(
        (chunk) {
          final id = _requestId;
          if (id == null || chunk.isEmpty) return;
          onFrame?.call(_buildFrame(id, chunk));
        },
        onError: (Object error) {
          onEvent?.call({
            'type': 'micerror',
            'request_id': _requestId ?? requestId,
            'message': error.toString(),
          });
          _cleanup();
        },
        cancelOnError: true,
      );
    } catch (e) {
      onEvent?.call({
        'type': 'micerror',
        'request_id': requestId,
        'message': '启动录音失败: $e',
      });
    }
  }

  /// 结束录音
  Future<void> stop({bool silent = false}) async {
    final id = _requestId;
    await _cleanup();
    if (!silent && id != null) {
      onEvent?.call({'type': 'micstopped', 'request_id': id});
    }
  }

  Future<void> _cleanup() async {
    await _subscription?.cancel();
    _subscription = null;
    _requestId = null;
    try {
      await _recorder.stop();
    } catch (_) {}
  }

  /// 帧格式："LTV1" + kind(1=PCM16) + 3 字节保留 + request_id(u64 LE) + PCM
  Uint8List _buildFrame(int requestId, Uint8List pcm) {
    final frame = Uint8List(_headerLength + pcm.length);
    frame[0] = 0x4C; // L
    frame[1] = 0x54; // T
    frame[2] = 0x56; // V
    frame[3] = 0x31; // 1
    frame[4] = 1; // kind: PCM16LE
    ByteData.sublistView(frame, 8, 16)
        .setUint64(0, requestId, Endian.little);
    frame.setRange(_headerLength, frame.length, pcm);
    return frame;
  }

  Future<void> dispose() async {
    await _cleanup();
  }
}
