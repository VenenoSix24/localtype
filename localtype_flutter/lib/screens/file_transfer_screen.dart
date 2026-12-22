import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import '../providers/local_type_provider.dart';
import '../services/file_transfer_service.dart';

class FileTransferScreen extends StatelessWidget {
  const FileTransferScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final provider = Provider.of<LocalTypeProvider>(context);
    final tasks = provider.fileTasks;
    final connected =
        provider.status == ConnectionStatus.connected &&
            provider.authStatus == AuthStatus.authenticated;

    return Scaffold(
      appBar: AppBar(
        title: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(Icons.folder_shared_rounded,
                size: 22, color: theme.colorScheme.primary),
            const SizedBox(width: 8),
            const Text('文件传输'),
          ],
        ),
        centerTitle: true,
      ),
      body: ListView(
        padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 16),
        children: [
          Container(
            padding: const EdgeInsets.all(20),
            decoration: BoxDecoration(
              color: theme.colorScheme.surfaceContainer,
              borderRadius: BorderRadius.circular(24),
              border: Border.all(
                color: theme.colorScheme.outlineVariant.withValues(alpha: 0.3),
              ),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Icon(
                      connected
                          ? Icons.link_rounded
                          : Icons.link_off_rounded,
                      size: 18,
                      color: connected
                          ? theme.colorScheme.primary
                          : theme.colorScheme.outline,
                    ),
                    const SizedBox(width: 8),
                    Text(
                      connected ? '已连接，可双向互传' : '未连接电脑',
                      style: theme.textTheme.titleSmall?.copyWith(
                        fontWeight: FontWeight.bold,
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 8),
                Text(
                  '手机 → 电脑：选择文件发送；电脑 → 手机：电脑端发起后会显示在这里。'
                  '接收的文件保存在应用外置目录 /LocalType 下。',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
                const SizedBox(height: 16),
                SizedBox(
                  width: double.infinity,
                  child: FilledButton.icon(
                    onPressed: connected
                        ? () => provider.pickAndSendFile()
                        : null,
                    icon: const Icon(Icons.upload_file_rounded),
                    label: const Text('选择文件发送到电脑'),
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 20),
          Text(
            '传输记录',
            style: theme.textTheme.titleSmall
                ?.copyWith(fontWeight: FontWeight.bold),
          ),
          const SizedBox(height: 8),
          if (tasks.isEmpty)
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 32),
              child: Column(
                children: [
                  Icon(Icons.inbox_rounded,
                      size: 42, color: theme.colorScheme.outline),
                  const SizedBox(height: 8),
                  Text(
                    '暂无传输任务',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.outline,
                    ),
                  ),
                ],
              ),
            )
          else
            ...tasks.map((task) => _TaskTile(task: task)),
          const SizedBox(height: 32),
        ],
      ),
    );
  }
}

class _TaskTile extends StatelessWidget {
  const _TaskTile({required this.task});

  final FileTransferTask task;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final isIn = task.direction == 'in';
    final status = task.error != null
        ? task.error!
        : task.done
            ? '已完成'
            : '${_formatBytes(task.received)} / ${_formatBytes(task.total)}';

    return Container(
      margin: const EdgeInsets.only(bottom: 10),
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: theme.colorScheme.surfaceContainer,
        borderRadius: BorderRadius.circular(18),
        border: Border.all(
          color: theme.colorScheme.outlineVariant.withValues(alpha: 0.25),
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(
                isIn ? Icons.download_rounded : Icons.upload_rounded,
                size: 18,
                color: isIn ? Colors.green : theme.colorScheme.primary,
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  task.name,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: theme.textTheme.bodyMedium
                      ?.copyWith(fontWeight: FontWeight.w600),
                ),
              ),
              const SizedBox(width: 8),
              Text(
                status,
                style: theme.textTheme.labelSmall?.copyWith(
                  color: task.error != null
                      ? theme.colorScheme.error
                      : theme.colorScheme.outline,
                ),
              ),
            ],
          ),
          const SizedBox(height: 8),
          ClipRRect(
            borderRadius: BorderRadius.circular(6),
            child: LinearProgressIndicator(
              value: task.done ? 1.0 : task.progress,
              minHeight: 5,
              backgroundColor:
                  theme.colorScheme.outlineVariant.withValues(alpha: 0.3),
              color: task.error != null
                  ? theme.colorScheme.error
                  : theme.colorScheme.primary,
            ),
          ),
          if (task.path != null) ...[
            const SizedBox(height: 6),
            Text(
              task.path!,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.labelSmall
                  ?.copyWith(color: theme.colorScheme.outline),
            ),
          ],
        ],
      ),
    );
  }
}

String _formatBytes(int bytes) {
  if (bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  var value = bytes.toDouble();
  var index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index++;
  }
  return '${value.toStringAsFixed(index == 0 ? 0 : 1)} ${units[index]}';
}
