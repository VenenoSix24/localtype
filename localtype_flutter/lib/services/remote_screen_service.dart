import 'dart:typed_data';

/// 手机查看/控制电脑屏幕（M5）
///
/// 电脑把屏幕帧按 `LTF2`（channel = screen）下发，这里只保留最新一帧供界面渲染；
/// 触控/键盘事件通过 `remoteinput` JSON 上行，由电脑端 enigo 注入。
class RemoteScreenService {
  /// 向电脑发送 JSON（由 provider 注入 WebSocket 发送逻辑）
  void Function(Map<String, dynamic> message)? onJson;

  /// 状态变化（用于 UI 刷新）
  void Function()? onChanged;

  Uint8List? _latest;
  bool _active = false;
  int _width = 1280;
  int _height = 720;
  int _fps = 10;
  int _frames = 0;
  int _lastFrameBytes = 0;
  String? _error;

  Uint8List? get latest => _latest;
  bool get active => _active;
  int get width => _width;
  int get height => _height;
  int get fps => _fps;
  int get frames => _frames;
  int get lastFrameBytes => _lastFrameBytes;
  String? get error => _error;

  /// 收到电脑下发的屏幕帧（JPEG）
  void handleFrame(Uint8List jpeg) {
    if (jpeg.isEmpty) return;
    _latest = jpeg;
    _lastFrameBytes = jpeg.length;
    _frames++;
    onChanged?.call();
  }

  /// 电脑通知屏幕流开始
  void handleStreamStart(Map<String, dynamic> msg) {
    _active = true;
    _width = (msg['width'] as num?)?.toInt() ?? _width;
    _height = (msg['height'] as num?)?.toInt() ?? _height;
    _fps = (msg['fps'] as num?)?.toInt() ?? _fps;
    _frames = 0;
    _error = null;
    onChanged?.call();
  }

  void handleStreamStop() {
    _active = false;
    _latest = null;
    onChanged?.call();
  }

  /// 请求开始查看电脑屏幕
  void requestStart({int fps = 10, int width = 1280}) {
    _error = null;
    _active = true;
    _fps = fps;
    _width = width;
    _frames = 0;
    _send({'type': 'screenstart', 'fps': fps, 'width': width});
    onChanged?.call();
  }

  void requestStop() {
    _active = false;
    _send({'type': 'screenstop'});
    onChanged?.call();
  }

  void setError(String? message) {
    _error = message;
    onChanged?.call();
  }

  /// 鼠标/键盘事件（x、y 为 0..1 的归一化坐标）
  void sendInput({
    required String kind,
    double? x,
    double? y,
    String? button,
    double? dy,
    String? key,
    List<String>? mods,
    String? text,
  }) {
    _send({
      'type': 'remoteinput',
      'kind': kind,
      if (x != null) 'x': x,
      if (y != null) 'y': y,
      if (button != null) 'button': button,
      if (dy != null) 'dy': dy,
      if (key != null) 'key': key,
      if (mods != null) 'mods': mods,
      if (text != null) 'text': text,
    });
  }

  /// 电源操作：sleep / hibernate / lock
  void sendPower(String action) {
    _send({'type': 'power', 'action': action});
  }

  /// 音量（0-100）与静音
  void setVolume(double percent, {bool? mute}) {
    _send({
      'type': 'volume',
      'level': percent,
      if (mute != null) 'mute': mute,
    });
  }

  void _send(Map<String, dynamic> message) {
    try {
      onJson?.call(message);
    } catch (_) {}
  }
}
