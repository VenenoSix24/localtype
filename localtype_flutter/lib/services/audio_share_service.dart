import 'dart:async';

import 'package:flutter/services.dart';

/// 电脑音频下行播放（M3）
///
/// 电脑端开始共享时发 `audiostreamstart`，随后推 `LTF2`（channel = audio.down）
/// 的 PCM16LE 帧；这里把 PCM 交给原生 AudioTrack 播放。
class AudioShareService {
  static const _channel = MethodChannel('localtype/audio');

  bool _playing = false;
  int _sampleRate = 0;
  int _channels = 0;
  int _frames = 0;

  bool get isPlaying => _playing;
  int get sampleRate => _sampleRate;
  int get channels => _channels;
  int get frames => _frames;

  Future<void> start(int sampleRate, int channels) async {
    try {
      final ok = await _channel.invokeMethod<bool>('start', {
        'rate': sampleRate,
        'channels': channels,
      });
      _playing = ok ?? false;
    } on PlatformException {
      _playing = false;
    }
    _sampleRate = sampleRate;
    _channels = channels;
    _frames = 0;
  }

  /// 写入一帧 PCM16LE（非阻塞；原生侧落后过多会丢弃）
  void write(Uint8List pcm) {
    if (!_playing || pcm.isEmpty) return;
    _frames++;
    unawaited(_channel.invokeMethod('write', pcm).catchError((Object _) {}));
  }

  Future<void> stop() async {
    _playing = false;
    try {
      await _channel.invokeMethod('stop');
    } catch (_) {}
  }
}
