import 'dart:async';
import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:crypto/crypto.dart';
import 'package:file_picker/file_picker.dart';
import 'package:path_provider/path_provider.dart';

/// 单条文件传输任务（手机侧展示用）
class FileTransferTask {
  FileTransferTask({
    required this.transferId,
    required this.name,
    required this.direction,
    required this.total,
  });

  final int transferId;
  final String name;
  /// 'in' = 电脑→手机，'out' = 手机→电脑
  final String direction;
  final int total;

  int received = 0;
  bool done = false;
  String? error;
  String? path;

  double get progress => total > 0 ? math.min(1.0, received / total) : 0.0;
}

class _Inbound {
  _Inbound({
    required this.part,
    required this.task,
    required this.raf,
    required this.total,
    required this.received,
  });

  final File part;
  final FileTransferTask task;
  final RandomAccessFile raf;
  final int total;
  int received;
}

class _Outbound {
  _Outbound({required this.file, required this.total, required this.task});

  final File file;
  final int total;
  final FileTransferTask task;
  int acked = 0;
  bool streaming = false;
  Completer<void>? gate;
}

/// 双向文件传输：
/// - 手机 → 电脑：fileoffer → 电脑 fileaccept(offset) → 二进制分块 → 等 fileack
/// - 电脑 → 手机：收到 fileoffer → 回 fileaccept(offset) → 写分块 → 回 fileack
///
/// 二进制帧格式与桌面端一致：`"LTF2"` + ver + ch + flags(u16) + stream_id(u32)
/// + seq(u32) + ts_ms(u32) + payload（20 字节头）。
class FileTransferService {
  static const int chunkSize = 512 * 1024;
  static const int _windowBytes = chunkSize * 8;
  static const int _channelFile = 4;
  static const int _flagLast = 1 << 1;

  /// 发送 JSON 控制消息（由 provider 注入）
  void Function(Map<String, dynamic> message)? onJson;

  /// 发送二进制帧（由 provider 注入）
  void Function(Uint8List frame)? onBinary;

  /// 任务状态变化回调
  void Function()? onChanged;

  final List<FileTransferTask> _tasks = [];
  final Map<int, _Inbound> _inbound = {};
  final Map<int, _Outbound> _outbound = {};

  List<FileTransferTask> get tasks => List.unmodifiable(_tasks);

  /// 选择文件并发送给电脑
  Future<FileTransferTask?> pickAndSend() async {
    final result = await FilePicker.platform.pickFiles();
    if (result == null || result.files.isEmpty) return null;
    final path = result.files.first.path;
    if (path == null) throw Exception('无法读取文件路径');
    return sendFile(path);
  }

  /// 发送指定路径的文件
  Future<FileTransferTask> sendFile(String path) async {
    final file = File(path);
    if (!await file.exists()) throw Exception('文件不存在');
    final total = await file.length();
    final name = _sanitize(path.split(Platform.pathSeparator).last);
    final id = DateTime.now().millisecondsSinceEpoch.remainder(0x7FFFFFFF);

    final task = FileTransferTask(
      transferId: id,
      name: name,
      direction: 'out',
      total: total,
    );
    _tasks.insert(0, task);
    _outbound[id] = _Outbound(file: file, total: total, task: task);
    onChanged?.call();

    String? hash;
    try {
      hash = await _sha256OfFile(file);
    } catch (_) {}

    onJson?.call({
      'type': 'fileoffer',
      'transfer_id': id,
      'name': name,
      'size': total,
      if (hash != null) 'sha256': hash,
    });
    return task;
  }

  /// 电脑请求发文件给手机
  Future<void> handleOffer(Map<String, dynamic> msg) async {
    final id = (msg['transfer_id'] as num?)?.toInt();
    if (id == null || _inbound.containsKey(id)) return;
    final name = _sanitize(msg['name'] as String? ?? 'file');
    final total = (msg['size'] as num?)?.toInt() ?? 0;

    final dir = await _receiveDir();
    final part = File('${dir.path}/.$name.$id.ltpart');
    var offset = 0;
    if (await part.exists()) {
      final len = await part.length();
      offset = len - len % chunkSize;
    }

    final raf = await part.open(mode: FileMode.append);
    if (await part.length() != offset) {
      await raf.truncate(offset);
    }
    await raf.setPosition(offset);

    final task = FileTransferTask(
      transferId: id,
      name: name,
      direction: 'in',
      total: total,
    )..received = offset;
    _tasks.insert(0, task);
    _inbound[id] = _Inbound(
      part: part,
      task: task,
      raf: raf,
      total: total,
      received: offset,
    );
    onChanged?.call();
    onJson?.call({'type': 'fileaccept', 'transfer_id': id, 'offset': offset});
  }

  /// 处理二进制帧（文件通道）
  void handleChunk(Uint8List frame) {
    if (frame.length < 20) return;
    if (frame[0] != 0x4C || frame[1] != 0x54 || frame[2] != 0x46 || frame[3] != 0x32) {
      return;
    }
    if (frame[5] != _channelFile) return;

    final header = ByteData.sublistView(frame, 0, 20);
    final flags = header.getUint16(6, Endian.little);
    final id = header.getUint32(8, Endian.little);
    final inbound = _inbound[id];
    if (inbound == null) return;

    final payload = frame.sublist(20);
    inbound.raf.writeFromSync(payload);
    inbound.received += payload.length;
    inbound.task.received = inbound.received;
    onChanged?.call();
    onJson?.call({
      'type': 'fileack',
      'transfer_id': id,
      'received': inbound.received,
    });

    if ((flags & _flagLast) != 0 || inbound.received >= inbound.total) {
      _finishInbound(id);
    }
  }

  /// 电脑接受手机发送的请求
  Future<void> handleAccept(Map<String, dynamic> msg) async {
    final id = (msg['transfer_id'] as num?)?.toInt();
    if (id == null) return;
    final offset = (msg['offset'] as num?)?.toInt() ?? 0;
    final out = _outbound[id];
    if (out == null || out.streaming) return;
    out.streaming = true;
    out.acked = offset - offset % chunkSize;
    unawaited(_stream(id, out, offset));
  }

  /// 电脑回报已接收字节数
  void handleAck(Map<String, dynamic> msg) {
    final id = (msg['transfer_id'] as num?)?.toInt();
    if (id == null) return;
    final received = (msg['received'] as num?)?.toInt() ?? 0;
    final out = _outbound[id];
    if (out == null) return;

    out.acked = received;
    out.task.received = math.min(received, out.total);
    final gate = out.gate;
    out.gate = null;
    if (gate != null && !gate.isCompleted) gate.complete();

    if (received >= out.total && !out.task.done) {
      out.task
        ..done = true
        ..received = out.total;
      _outbound.remove(id);
    }
    onChanged?.call();
  }

  /// 电脑拒绝接收
  void handleReject(Map<String, dynamic> msg) {
    final id = (msg['transfer_id'] as num?)?.toInt();
    if (id == null) return;
    final out = _outbound.remove(id);
    final task = out?.task;
    if (task != null) {
      task.error = (msg['reason'] as String?) ?? '对方拒绝接收';
      task.done = false;
    }
    onChanged?.call();
  }

  void handleRemoteComplete(Map<String, dynamic> msg) {
    final id = (msg['transfer_id'] as num?)?.toInt();
    if (id == null) return;
    final out = _outbound[id];
    if (out == null) return;
    out.task
      ..received = out.total
      ..done = true;
    _outbound.remove(id);
    onChanged?.call();
  }

  Future<void> _stream(int id, _Outbound out, int offset) async {
    final aligned = offset - offset % chunkSize;
    RandomAccessFile? raf;
    try {
      raf = await out.file.open();
      await raf.setPosition(aligned);
      var position = aligned;
      var seq = aligned ~/ chunkSize;

      while (position < out.total) {
        while (position >= out.acked + _windowBytes) {
          final gate = Completer<void>();
          out.gate = gate;
          await gate.future.timeout(const Duration(seconds: 30));
        }

        final length = math.min(chunkSize, out.total - position);
        final data = await raf.read(length);
        if (data.isEmpty) break;
        final last = position + data.length >= out.total;
        onBinary?.call(_encodeFrame(id, seq, data, last: last));
        position += data.length;
        seq++;
        out.task.received = position;
        onChanged?.call();
      }
    } catch (e) {
      out.task.error = e is TimeoutException ? '电脑端确认超时' : '发送失败: $e';
      onChanged?.call();
    } finally {
      await raf?.close();
    }
  }

  Future<void> _finishInbound(int id) async {
    final inbound = _inbound.remove(id);
    if (inbound == null) return;
    try {
      await inbound.raf.flush();
      await inbound.raf.close();
    } catch (_) {}

    if (inbound.received != inbound.total) {
      inbound.task.error = '接收不完整（${inbound.received}/${inbound.total}）';
      onChanged?.call();
      return;
    }

    try {
      final dir = await _receiveDir();
      final target = await _uniqueFile(dir, inbound.task.name);
      await inbound.part.rename(target.path);
      inbound.task
        ..received = inbound.total
        ..done = true
        ..path = target.path;
    } catch (e) {
      inbound.task.error = '保存失败: $e';
    }
    onChanged?.call();
  }

  Uint8List _encodeFrame(int streamId, int seq, List<int> payload,
      {bool last = false}) {
    final frame = Uint8List(20 + payload.length);
    final header = ByteData.sublistView(frame, 0, 20);
    frame[0] = 0x4C; // L
    frame[1] = 0x54; // T
    frame[2] = 0x46; // F
    frame[3] = 0x32; // 2
    header.setUint8(4, 1); // version
    header.setUint8(5, _channelFile);
    header.setUint16(6, last ? _flagLast : 0, Endian.little);
    header.setUint32(8, streamId, Endian.little);
    header.setUint32(12, seq, Endian.little);
    header.setUint32(
        16, DateTime.now().millisecondsSinceEpoch.remainder(0xFFFFFFFF),
        Endian.little);
    frame.setRange(20, frame.length, payload);
    return frame;
  }

  Future<String> _sha256OfFile(File file) async {
    final sink = _DigestSink();
    final input = sha256.startChunkedConversion(sink);
    await for (final chunk in file.openRead()) {
      input.add(chunk);
    }
    input.close();
    return sink.value.toString();
  }

  Future<Directory> _receiveDir() async {
    Directory? base;
    try {
      base = await getExternalStorageDirectory();
    } catch (_) {}
    base ??= await getApplicationDocumentsDirectory();
    final dir = Directory('${base.path}/LocalType');
    if (!await dir.exists()) {
      await dir.create(recursive: true);
    }
    return dir;
  }

  Future<File> _uniqueFile(Directory dir, String name) async {
    var target = File('${dir.path}/$name');
    if (!await target.exists()) return target;
    final dot = name.lastIndexOf('.');
    final stem = dot > 0 ? name.substring(0, dot) : name;
    final ext = dot > 0 ? name.substring(dot) : '';
    for (var i = 1; i < 1000; i++) {
      target = File('${dir.path}/$stem ($i)$ext');
      if (!await target.exists()) return target;
    }
    return File('${dir.path}/$stem-${DateTime.now().millisecondsSinceEpoch}$ext');
  }

  String _sanitize(String raw) {
    final base = raw.replaceAll('\\', '/').split('/').last.trim();
    final cleaned = base.replaceAll(RegExp(r'[\\/:*?"<>|\x00-\x1F]'), '_');
    if (cleaned.isEmpty || cleaned == '.' || cleaned == '..') return 'file';
    return cleaned;
  }
}

class _DigestSink implements Sink<Digest> {
  Digest? _digest;

  Digest get value => _digest ?? sha256.convert(const []);

  @override
  void add(Digest data) => _digest = data;

  @override
  void close() {}
}
