import 'dart:async';

import 'package:get_it/get_it.dart';
import 'package:material_ui/material_ui.dart';
import 'package:provider/provider.dart';

import '../../../core/strings.dart';
import '../../../data/models/computer.dart';
import '../../computer/view/computer_screen.dart';
import '../viewmodel/home_view_model.dart';
import 'pairing_code_view.dart';

/// Tela inicial.
class HomeScreen extends StatefulWidget {
  const HomeScreen({super.key});

  @override
  State<HomeScreen> createState() => _HomeScreenState();
}

class _HomeScreenState extends State<HomeScreen> {
  final _viewModel = GetIt.I<HomeViewModel>();
  late final AppLifecycleListener _lifecycle;

  /// Convite cuja pergunta já está na tela.
  String? _asked;

  /// Último compartilhamento (ou falha) já mostrado.
  Object? _shown;

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(
      onShow: () => unawaited(_viewModel.resume()),
      onHide: () => unawaited(_viewModel.pause()),
    );
    _viewModel.addListener(_onChange);
    unawaited(_viewModel.resume());
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    _viewModel.removeListener(_onChange);
    _viewModel.dispose();
    super.dispose();
  }

  void _onChange() {
    // A escolha do computador fica nesta tela: volta para ela se havia uma
    // conversa aberta.
    final arrived = _viewModel.shared ?? _viewModel.shareFailure;
    if (arrived != null && arrived != _shown) Navigator.popUntil(context, (route) => route.isFirst);
    _shown = arrived;
    final invite = _viewModel.shared?.invite;
    if (invite != null && invite != _asked) {
      _asked = invite;
      unawaited(_acceptInvite(invite));
    }
  }

  /// O link pode ter vindo de qualquer lugar: sempre pergunta antes.
  Future<void> _acceptInvite(String invite) async {
    final name = await _viewModel.readInvite(invite);
    await _viewModel.dropShared();
    _asked = null;
    if (name == null || !mounted) return;
    final yes = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(tr('Connect to $name?', 'Conectar a $name?')),
        actions: [
          TextButton(onPressed: () => Navigator.pop(context, false), child: Text(tr('No', 'Não'))),
          FilledButton(onPressed: () => Navigator.pop(context, true), child: Text(tr('Connect', 'Conectar'))),
        ],
      ),
    );
    if (yes ?? false) await _finish(_viewModel.pairWithInvite(invite, name));
  }

  /// Depois de parear: pergunta de quem é e abre a conversa.
  Future<void> _finish(Future<Computer?> pairing) async {
    final computer = await pairing;
    if (computer == null || !mounted) return;
    final mine = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(tr('Whose computer is ${computer.name}?', 'De quem é ${computer.name}?')),
        content: Text(tr(
          'Your own computers send files without asking.',
          'Os seus computadores enviam arquivos sem perguntar.',
        )),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: Text(tr("Someone else's", 'De outra pessoa')),
          ),
          FilledButton(onPressed: () => Navigator.pop(context, true), child: Text(tr('Mine', 'Meu'))),
        ],
      ),
    );
    if (mine ?? false) await _viewModel.setMine(computer.id, mine: true);
    if (mounted) _open(computer);
  }

  void _open(Computer computer) => unawaited(
        Navigator.push(context, MaterialPageRoute<void>(builder: (_) => ComputerScreen(id: computer.id))),
      );

  Future<void> _typeAddress() async {
    final address = await showDialog<String>(context: context, builder: (_) => const _AddressDialog());
    if (address != null && address.trim().isNotEmpty) {
      await _finish(_viewModel.pairWithCode(address, address.trim()));
    }
  }

  @override
  Widget build(BuildContext context) => ListenableProvider.value(
        value: _viewModel,
        child: Consumer<HomeViewModel>(
          builder: (context, vm, _) => Scaffold(
            appBar: AppBar(
              title: const Row(
                children: [
                  _Logo(32),
                  SizedBox(width: 12),
                  Text('KalangOS Link'),
                ],
              ),
            ),
            body: SafeArea(
              child: switch (vm) {
                HomeViewModel(:final pairingCode?) => PairingCodeView(
                    pairing: pairingCode,
                    onAnswer: ({required same}) => unawaited(vm.answerPairing(same: same)),
                  ),
                HomeViewModel(opening: true) => const Center(child: CircularProgressIndicator()),
                _ => _list(context, vm),
              },
            ),
          ),
        ),
      );

  Widget _list(BuildContext context, HomeViewModel vm) {
    final theme = Theme.of(context);
    final sharing = vm.shared != null && vm.shared!.invite == null;
    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        if (sharing)
          ListTile(
            title: Text(tr('Send to', 'Enviar para')),
            trailing: TextButton(
              onPressed: () => unawaited(vm.dropShared()),
              child: Text(tr('Cancel', 'Cancelar')),
            ),
          ),
        if (vm.shareFailure case final failure?)
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Text(failureText(failure, ''), style: TextStyle(color: theme.colorScheme.error)),
            ),
          ),
        if (vm.problem case final problem?)
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Text(
                failureText(problem.failure, problem.name.isEmpty ? tr('the computer', 'o computador') : problem.name),
                style: TextStyle(color: theme.colorScheme.error),
              ),
            ),
          ),
        for (final computer in vm.computers)
          Padding(
            padding: const EdgeInsets.only(top: 8),
            child: Card(
              child: ListTile(
                leading: const Icon(Icons.computer),
                title: Text(computer.name),
                subtitle: Text(
                  computer.connected ? tr('Connected', 'Conectado') : tr('Not on this network', 'Não está nesta rede'),
                ),
                enabled: !sharing || computer.connected,
                onTap: () {
                  if (sharing) unawaited(vm.sendShared(computer.id));
                  _open(computer);
                },
              ),
            ),
          ),
        if (!sharing) ..._connect(theme, vm),
      ],
    );
  }

  List<Widget> _connect(ThemeData theme, HomeViewModel vm) => [
        const SizedBox(height: 24),
        if (vm.computers.isEmpty) ...[
          const Align(alignment: AlignmentDirectional.centerStart, child: _Logo(96)),
          const SizedBox(height: 24),
          Text(
            tr('Your phone and your computer, together', 'Seu celular e seu computador, juntos'),
            style: theme.textTheme.headlineSmall,
          ),
          const SizedBox(height: 8),
        ],
        Text(tr('Connect to a computer', 'Conectar a um computador'), style: theme.textTheme.titleMedium),
        const SizedBox(height: 8),
        if (vm.pairingWith case final name?)
          ListTile(
            leading: const SizedBox.square(dimension: 24, child: CircularProgressIndicator(strokeWidth: 2)),
            title: Text(tr('Connecting to $name', 'Conectando a $name')),
          )
        else ...[
          for (final computer in vm.pairable)
            Card(
              child: ListTile(
                leading: const Icon(Icons.add_to_queue),
                title: Text(computer.name),
                onTap: () => unawaited(_finish(vm.pairWithCode(computer.address, computer.name))),
              ),
            ),
          if (vm.pairable.isEmpty)
            Text(
              tr(
                'Looking for computers. On the computer, open the page to connect a device.',
                'Procurando computadores. No computador, abra a página de conectar um aparelho.',
              ),
              style: TextStyle(color: theme.colorScheme.onSurfaceVariant),
            ),
          Align(
            alignment: AlignmentDirectional.centerStart,
            child: TextButton(
              onPressed: () => unawaited(_typeAddress()),
              child: Text(tr('Type the address', 'Digitar o endereço')),
            ),
          ),
        ],
      ];
}

/// Ícone do KalangOS (assets/logo).
class _Logo extends StatelessWidget {
  const _Logo(this.size);

  final double size;

  @override
  Widget build(BuildContext context) => Image.asset(
        'assets/icon.png',
        width: size,
        height: size,
        filterQuality: FilterQuality.medium,
        // O nome já está escrito ao lado.
        excludeFromSemantics: true,
      );
}

class _AddressDialog extends StatefulWidget {
  const _AddressDialog();

  @override
  State<_AddressDialog> createState() => _AddressDialogState();
}

class _AddressDialogState extends State<_AddressDialog> {
  final _controller = TextEditingController();

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
        title: Text(tr('Computer address', 'Endereço do computador')),
        content: TextField(
          controller: _controller,
          autofocus: true,
          keyboardType: TextInputType.url,
          decoration: const InputDecoration(hintText: '192.168.0.10'),
          onSubmitted: (text) => Navigator.pop(context, text),
        ),
        actions: [
          TextButton(onPressed: () => Navigator.pop(context), child: Text(tr('Cancel', 'Cancelar'))),
          FilledButton(
            onPressed: () => Navigator.pop(context, _controller.text),
            child: Text(tr('Connect', 'Conectar')),
          ),
        ],
      );
}
