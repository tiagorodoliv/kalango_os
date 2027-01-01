import 'dart:async';

import 'package:get_it/get_it.dart';
import 'package:material_ui/material_ui.dart';
import 'package:provider/provider.dart';

import '../../../core/strings.dart';
import '../../../data/models/computer.dart';
import '../../../data/repositories/screen_repository.dart';
import '../../../shared/watched_banner.dart';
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

  /// Pedido para ver esta tela cuja pergunta está aberta, e como fechá-la.
  String? _screenAsked;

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
    final ask = _viewModel.screenAsk;
    if (ask != null && ask.id != _screenAsked) unawaited(_answerScreen(ask));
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

  /// Um computador quer ver este celular: pergunta por cima de tudo. O
  /// Android pergunta de novo em seguida.
  Future<void> _answerScreen(ScreenAsk ask) async {
    _screenAsked = ask.id;
    final name = _viewModel.computerName(ask.peer);
    final control = ask.control && await _viewModel.controlActive();
    if (!mounted) return;
    final yes = await showDialog<bool>(
      context: context,
      barrierDismissible: false,
      builder: (context) => _ScreenQuestion(viewModel: _viewModel, ask: ask, name: name, control: control),
    );
    // Nulo: quem pediu desistiu.
    if (yes != null) await _viewModel.answerScreen(accept: yes, name: name);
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
        const WatchedBanner(),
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

/// "PC quer ver esta tela"; fecha sozinha se o computador desistir.
class _ScreenQuestion extends StatefulWidget {
  const _ScreenQuestion({required this.viewModel, required this.ask, required this.name, required this.control});

  final HomeViewModel viewModel;
  final ScreenAsk ask;
  final String name;

  /// Vai poder controlar também.
  final bool control;

  @override
  State<_ScreenQuestion> createState() => _ScreenQuestionState();
}

class _ScreenQuestionState extends State<_ScreenQuestion> {
  bool _closed = false;

  @override
  void initState() {
    super.initState();
    widget.viewModel.addListener(_check);
    WidgetsBinding.instance.addPostFrameCallback((_) => _check());
  }

  @override
  void dispose() {
    widget.viewModel.removeListener(_check);
    super.dispose();
  }

  void _check() {
    if (widget.viewModel.screenAsk?.id != widget.ask.id) _close(null);
  }

  void _close(bool? answer) {
    if (_closed || !mounted) return;
    _closed = true;
    // Esta pergunta, e não a de cima: fora da tela podem se juntar várias, e a
    // vencida fecharia a nova.
    Navigator.of(context).removeRoute(ModalRoute.of(context)!, answer);
  }

  @override
  Widget build(BuildContext context) => PopScope(
        canPop: false,
        child: AlertDialog(
          title: Text(
            widget.control
                ? tr('Let ${widget.name} control this phone?', 'Deixar ${widget.name} controlar este celular?')
                : tr('Show this screen to ${widget.name}?', 'Mostrar esta tela para ${widget.name}?'),
          ),
          content: Text(tr(
            'Everything on the screen will be visible there until you stop. Android will ask once more.',
            'Tudo o que estiver na tela vai aparecer lá até você parar. O Android vai perguntar mais uma vez.',
          )),
          actions: [
            TextButton(onPressed: () => _close(false), child: Text(tr('No', 'Não'))),
            FilledButton(onPressed: () => _close(true), child: Text(tr('Allow', 'Permitir'))),
          ],
        ),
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
