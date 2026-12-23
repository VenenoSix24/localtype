import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/services.dart';

/// 手机摄像头推流（M4）
///
/// 原生层用 Camera2 + ImageReader(JPEG) 出帧，通过 `localtype/camera`
/// 通道的 `frame` 方法回传 JPEG；这里把每帧打包成 `LTF2`（channel = video）
/// 发给电脑做预览。
class CameraService {
  static const _channel = MethodChannel('localtype/camera');
  static const int _headerLength = 20;
  static const int _channelVideo = 3;
  static const int _flagKeyframe = 1 << 0;
  static const int _streamId = 1;

  final StreamController<Uint8List> _frames =
      StreamController<Uint8List>.broadcast();
  Stream<Uint8List> get frames => _frames.stream;

  /// 发送二进制帧（由 provider 注入 WebSocket 发送逻辑）
  void Function(Uint8List frame)? onBinary;

  /// 状态变化（用于 UI 刷新）
  void Function()? onChanged;

  bool _streaming = false;
  bool _front = false;
  int _width = 640;
  int _height = 480;
  int _sentFrames = 0;
  int _seq = 0;
  int _lastFrameBytes = 0;

  bool get isStreaming => _streaming;
  bool get front => _front;
  int get width => _width;
  int get height => _height;
  int get sentFrames => _sentFrames;
  int get lastFrameBytes => _lastFrameBytes;

  CameraService() {
    _channel.setMethodCallHandler(_handleNative);
  }

  Future<void> _handleNative(MethodCall call) async {
    if (call.method != 'frame') return;
    final data = call.arguments;
    if (data is! Uint8List || data.isEmpty) return;

    _lastFrameBytes = data.length;
    if (!_streaming) return;

    _frames.add(data);
    _sentFrames++;
    _seq = (_seq + 1) & 0xFFFFFFFF;
    try {
      onBinary?.call(_encodeFrame(data));
    } catch (_) {}
    if (_sentFrames % 10 == 0) onChanged?.call();
  }

  /// 开始推流（会触发摄像头权限申请）
  Future<bool> start({bool front = false, int width = 640, int height = 480}) async {
    try {
      final ok = await _channel.invokeMethod<bool>('start', {
        'front': front,
        'width': width,
        'height': height,
      });
      _streaming = ok ?? false;
    } on PlatformException {
      _streaming = false;
    }
    _front = front;
    _width = width;
    _height = height;
    if (_streaming) {
      _sentFrames = 0;
      _seq = 0;
    }
    onChanged?.call();
    return _streaming;
  }

  Future<void> stop() async {
    _streaming = false;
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
