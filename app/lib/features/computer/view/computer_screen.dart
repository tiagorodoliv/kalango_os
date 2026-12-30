import 'dart:async';

import 'package:get_it/get_it.dart';
import 'package:material_ui/material_ui.dart';
import 'package:provider/provider.dart';

import '../../../core/strings.dart';
import '../../../data/repositories/link_repository.dart';
import '../../../shared/watched_banner.dart';
import '../../remote_screen/view/remote_screen.dart';
import '../viewmodel/computer_view_model.dart';
import 'timeline_tile.dart';

/// Conversa e envios com um computador.
class ComputerScreen extends StatelessWidget {
  const ComputerScreen({required this.id, super.key});

  final String id;

  @override
  Widget build(BuildContext context) => ChangeNotifierProvider(
        create: (_) => ComputerViewModel(GetIt.I<LinkRepository>(), id),
        child: Consumer<ComputerViewModel>(builder: (context, vm, _) => _ComputerView(vm)),
      );
}

class _ComputerView extends StatefulWidget {
  const _ComputerView(this.viewModel);

  final ComputerViewModel viewModel;

  @override
  State<_ComputerView> createState() => _ComputerViewState();
}

class _ComputerViewState extends State<_ComputerView> {
  final _message = TextEditingController();

  /// Esquecido (por este lado ou pelo outro), a conversa não existe mais:
  /// volta para a lista. O view model avisou, e a tela foi refeita.
  @override
  void didUpdateWidget(_ComputerView old) {
    super.didUpdateWidget(old);
    if (widget.viewModel.computer != null) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) Navigator.of(context).popUntil((route) => route.isFirst);
    });
  }

  @override
  void dispose() {
    _message.dispose();
    super.dispose();
  }

  void _send() {
    unawaited(widget.viewModel.sendText(_message.text));
    _message.clear();
  }

  Future<void> _forget(String name) async {
    final yes = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(tr('Forget $name?', 'Esquecer $name?')),
        content: Text(tr('You will need to connect it again.', 'Será preciso conectar de novo.')),
        actions: [
          TextButton(onPressed: () => Navigator.pop(context, false), child: Text(tr('Cancel', 'Cancelar'))),
          FilledButton(onPressed: () => Navigator.pop(context, true), child: Text(tr('Forget', 'Esquecer'))),
        ],
      ),
    );
    if (yes ?? false) await widget.viewModel.forget();
  }

  @override
  Widget build(BuildContext context) {
    final vm = widget.viewModel;
    final theme = Theme.of(context);
    final computer = vm.computer;
    final items = vm.timeline.reversed.toList();
    return Scaffold(
      appBar: AppBar(
        title: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(computer?.name ?? ''),
            Text(
              vm.connected ? tr('Connected', 'Conectado') : tr('Out of reach', 'Fora de alcance'),
              style: theme.textTheme.bodySmall?.copyWith(color: theme.colorScheme.onSurfaceVariant),
            ),
          ],
        ),
        actions: [
          if (computer != null && computer.connected && computer.showsScreen)
            IconButton(
              onPressed: () => unawaited(
                Navigator.push(context, MaterialPageRoute<void>(builder: (_) => RemoteScreen(id: computer.id))),
              ),
              icon: const Icon(Icons.screen_share_outlined),
              tooltip: tr('See its screen', 'Ver a tela dele'),
            ),
          if (computer != null)
            PopupMenuButton<VoidCallback>(
              onSelected: (action) => action(),
              itemBuilder: (_) => [
                CheckedPopupMenuItem(
                  checked: computer.mine,
                  value: () => unawaited(vm.setMine(mine: !computer.mine)),
                  child: Text(tr('This computer is mine', 'Este computador é meu')),
                ),
                PopupMenuItem(
                  value: () => unawaited(_forget(computer.name)),
                  child: Text(tr('Forget computer', 'Esquecer computador')),
                ),
              ],
            ),
        ],
      ),
      body: SafeArea(
        child: Column(
          children: [
            const WatchedBanner(),
            Expanded(
              child: items.isEmpty
                  ? Center(
                      child: Padding(
                        padding: const EdgeInsets.all(32),
                        child: Text(
                          tr('Send a link, a note or a file.', 'Mande um link, um recado ou um arquivo.'),
                          textAlign: TextAlign.center,
                        ),
                      ),
                    )
                  : ListView.builder(
                      reverse: true,
                      padding: const EdgeInsets.all(16),
                      itemCount: items.length,
                      itemBuilder: (_, i) => TimelineTile(item: items[i], viewModel: vm),
                    ),
            ),
            if (vm.problem != null)
              Text(
                tr("Couldn't read the files.", 'Não consegui ler os arquivos.'),
                style: TextStyle(color: theme.colorScheme.error),
              ),
            Padding(
              padding: const EdgeInsets.all(8),
              child: Row(
                children: [
                  IconButton(
                    onPressed: vm.connected ? () => unawaited(vm.pickAndSend()) : null,
                    icon: const Icon(Icons.attach_file),
                    tooltip: tr('Send files', 'Enviar arquivos'),
                  ),
                  Expanded(
                    child: TextField(
                      controller: _message,
                      minLines: 1,
                      maxLines: 5,
                      decoration: InputDecoration(
                        hintText: tr('Message', 'Mensagem'),
                        border: const OutlineInputBorder(borderRadius: BorderRadius.all(Radius.circular(24))),
                        contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
                      ),
                    ),
                  ),
                  IconButton(
                    onPressed: vm.connected ? _send : null,
                    color: theme.colorScheme.primary,
                    icon: const Icon(Icons.send),
                    tooltip: tr('Send', 'Enviar'),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
