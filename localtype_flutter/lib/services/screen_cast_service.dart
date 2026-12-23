import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/services.dart';

/// 手机投屏到电脑（M5-④）
///
/// 原生层用 MediaProjection + VirtualDisplay 采集屏幕，按 JPEG 帧通过
/// `localtype/screen` 通道的 `frame` 方法回传；这里把每帧打包成 `LTF2`
///（channel = video, stream_id = 2）发给电脑，电脑端在
/// `http://127.0.0.1:8766/phone` 预览。
class ScreenCastService {
  static const _channel = MethodChannel('localtype/screen');
  static const int _headerLength = 20;
  static const int _channelVideo = 3;
  static const int _flagKeyframe = 1 << 0;
  static const int _streamId = 2;

  final StreamController<Uint8List> _frames =
      StreamController<Uint8List>.broadcast();
  Stream<Uint8List> get frames => _frames.stream;

  /// 发送二进制帧（由 provider 注入 WebSocket 发送逻辑）
  void Function(Uint8List frame)? onBinary;

  /// 状态变化（用于 UI 刷新）
  void Function()? onChanged;

  bool _casting = false;
  int _sentFrames = 0;
  int _seq = 0;
  int _lastFrameBytes = 0;

  bool get isCasting => _casting;
  int get sentFrames => _sentFrames;
  int get lastFrameBytes => _lastFrameBytes;

  ScreenCastService() {
    _channel.setMethodCallHandler(_handleNative);
  }

  Future<void> _handleNative(MethodCall call) async {
    if (call.method != 'frame') return;
    final data = call.arguments;
    if (data is! Uint8List || data.isEmpty) return;

    _lastFrameBytes = data.length;
    if (!_casting) return;

    _frames.add(data);
    _sentFrames++;
    _seq = (_seq + 1) & 0xFFFFFFFF;
    try {
      onBinary?.call(_encodeFrame(data));
    } catch (_) {}
    if (_sentFrames % 10 == 0) onChanged?.call();
  }

  /// 开始投屏（系统会弹出「是否允许录制/投放屏幕」授权框）
  Future<bool> start({int maxWidth = 720, int maxHeight = 1280}) async {
    try {
      final ok = await _channel.invokeMethod<bool>('start', {
        'maxWidth': maxWidth,
        'maxHeight': maxHeight,
      });
      _casting = ok ?? false;
    } on PlatformException {
      _casting = false;
    }
    if (_casting) {
      _sentFrames = 0;
      _seq = 0;
    }
    onChanged?.call();
    return _casting;
  }

  Future<void> stop() async {
    _casting = false;
    try {
      await _channel.invokeMethod('stop');
    } catch (_) {}
    onChanged?.call();
  }

  Future<void> dispose() async {
    await stop();
    await _frames.close();
  }

  /// 帧头与桌面端一致：LTF2 + ver + ch + flags(u16) + stream_id(u32) + seq(u32) + ts_ms(u32)
  Uint8List _encodeFrame(Uint8List jpeg) {
    final frame = Uint8List(_headerLength + jpeg.length);
    final header = ByteData.sublistView(frame, 0, _headerLength);
    frame[0] = 0x4C; // L
    frame[1] = 0x54; // T
    frame[2] = 0x46; // F
    frame[3] = 0x32; // 2
    header.setUint8(4, 1); // version
    header.setUint8(5, _channelVideo);
    header.setUint16(6, _flagKeyframe, Endian.little);
    header.setUint32(8, _streamId, Endian.little);
    header.setUint32(12, _seq, Endian.little);
    header.setUint32(
      16,
      DateTime.now().millisecondsSinceEpoch.remainder(0xFFFFFFFF),
      Endian.little,
    );
    frame.setRange(_headerLength, frame.length, jpeg);
    return frame;
  }
}
