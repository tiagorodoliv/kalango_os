import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../../core/strings.dart';
import '../../../data/models/timeline_item.dart';
import '../viewmodel/computer_view_model.dart';

String _size(int bytes) {
  if (bytes >= 1000000000) return '${(bytes / 1e9).toStringAsFixed(1)} GB';
  if (bytes >= 1000000) return '${(bytes / 1e6).toStringAsFixed(1)} MB';
  return '${(bytes / 1000).ceil()} kB';
}

/// Uma mensagem ou um envio na conversa.
class TimelineTile extends StatelessWidget {
  const TimelineTile({required this.item, required this.viewModel, super.key});

  final TimelineItem item;
  final ComputerViewModel viewModel;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Align(
      alignment: item.outgoing ? AlignmentDirectional.centerEnd : AlignmentDirectional.centerStart,
      child: ConstrainedBox(
        constraints: BoxConstraints(maxWidth: MediaQuery.sizeOf(context).width * 0.82),
        child: Card(
          color: item.outgoing ? scheme.surfaceContainerHigh : null,
          margin: const EdgeInsets.symmetric(vertical: 4),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                if (item.text case final text?) SelectableText(text) else ..._files(context),
                if (item.failure case final failure?)
                  Text(
                    failureText(failure, viewModel.computer?.name ?? ''),
                    style: TextStyle(color: scheme.error),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  List<Widget> _files(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final muted = TextStyle(color: scheme.onSurfaceVariant);
    final more = item.files.length - 3;
    final running = item.status == ItemStatus.active || item.status == ItemStatus.waiting;
    return [
      for (final name in item.files.take(3)) Text(name),
      if (more > 0) Text(tr('and $more more', 'e mais $more'), style: muted),
      if (item.total > 0) Text(_size(item.total), style: muted),
      if (item.runsCode && !item.outgoing)
        Text(
          tr('Contains a program. Open it only if you expected it.', 'Contém um programa. Abra só se você esperava.'),
          style: TextStyle(color: scheme.error),
        ),
      if (item.asking)
        Wrap(
          spacing: 8,
          children: [
            FilledButton(
              onPressed: () => unawaited(viewModel.answerOffer(item, accept: true)),
              child: Text(tr('Accept', 'Aceitar')),
            ),
            TextButton(
              onPressed: () => unawaited(viewModel.answerOffer(item, accept: false)),
              child: Text(tr('Decline', 'Recusar')),
            ),
          ],
        )
      else if (running) ...[
        const SizedBox(height: 8),
        LinearProgressIndicator(value: item.status == ItemStatus.active ? item.done / item.total.clamp(1, 1 << 62) : null),
        TextButton(
          onPressed: () => unawaited(viewModel.cancel(item)),
          child: Text(tr('Cancel', 'Cancelar')),
        ),
      ] else if (item.status == ItemStatus.done && item.outgoing)
        Text(tr('Sent', 'Enviado'), style: muted)
      else if (item.uris.length == 1)
        TextButton(
          onPressed: () => unawaited(_open(context, item.uris.first)),
          child: Text(tr('Open', 'Abrir')),
        )
      else if (item.uris.isNotEmpty)
        Text(tr('Saved in Downloads/KalangOS Link', 'Salvos em Downloads/KalangOS Link'), style: muted),
    ];
  }

  Future<void> _open(BuildContext context, String uri) async {
    final messenger = ScaffoldMessenger.of(context);
    if (!await viewModel.open(uri)) {
      messenger.showSnackBar(
        SnackBar(content: Text(tr('No app opens this file.', 'Nenhum app abre este arquivo.'))),
      );
    }
  }
}
