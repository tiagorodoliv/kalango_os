import 'dart:async';

import 'package:flutter/services.dart';
import 'package:get_it/get_it.dart';
import 'package:material_ui/material_ui.dart';
import 'package:provider/provider.dart';

import '../../../app/theme.dart';
import '../../../core/strings.dart';
import '../../../data/repositories/link_repository.dart';
import '../../../data/repositories/screen_repository.dart';
import '../viewmodel/remote_screen_view_model.dart';

/// A tela de um computador. Os gestos estão em `RemoteGestures`.
class RemoteScreen extends StatefulWidget {
  const RemoteScreen({required this.id, super.key});

  final String id;

  @override
  State<RemoteScreen> createState() => _RemoteScreenState();
}

class _RemoteScreenState extends State<RemoteScreen> {
  final _text = TextEditingController(text: RemoteScreenViewModel.blank);
  final _keyboard = FocusNode();
  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    unawaited(SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky));
    _keyboard.addListener(_turn);
    _turn();
    // Fora da tela o Android corta a conexão: fecha de vez.
    _lifecycle = AppLifecycleListener(onHide: () => Navigator.of(context).maybePop());
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    unawaited(SystemChrome.setPreferredOrientations(const []));
    _keyboard.dispose();
    _text.dispose();
    unawaited(SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge));
    super.dispose();
  }

  /// Deitado cabe a tela do computador; em pé cabem ela e o teclado.
  void _turn() => unawaited(SystemChrome.setPreferredOrientations(
        _keyboard.hasFocus
            ? const [DeviceOrientation.portraitUp]
            : const [DeviceOrientation.landscapeLeft, DeviceOrientation.landscapeRight],
      ));

  void _toggleKeyboard() {
    if (_keyboard.hasFocus) {
      _keyboard.unfocus();
    } else {
      _keyboard.requestFocus();
    }
  }

  @override
  Widget build(BuildContext context) => ChangeNotifierProvider(
        create: (_) => RemoteScreenViewModel(
          GetIt.I<ScreenRepository>(),
          GetIt.I<LinkRepository>(),
          widget.id,
          onHold: () => unawaited(HapticFeedback.mediumImpact()),
        ),
        child: Consumer<RemoteScreenViewModel>(
          builder: (context, vm, _) => Scaffold(
            backgroundColor: Colors.black,
            body: SafeArea(
              child: Column(
                children: [
                  Expanded(child: vm.size == null ? _waiting(context, vm) : _picture(vm)),
                  if (vm.size != null) _bar(context, vm),
                  // Fora da vista, mas na tela: é ele que chama o teclado.
                  SizedBox(
                    height: 1,
                    child: Opacity(
                      opacity: 0,
                      child: TextField(
                        controller: _text,
                        focusNode: _keyboard,
                        // No fim da tela (ou só vendo) o teclado fecha sozinho.
                        enabled: vm.size != null && vm.control,
                        // Sem sugestões, cada letra chega na hora.
                        keyboardType: TextInputType.visiblePassword,
                        autocorrect: false,
                        enableSuggestions: false,
                        textInputAction: TextInputAction.send,
                        onChanged: (text) {
                          if (vm.edited(text)) {
                            _text.value = const TextEditingValue(
                              text: RemoteScreenViewModel.blank,
                              selection: TextSelection.collapsed(offset: RemoteScreenViewModel.blank.length),
                            );
                          }
                        },
                        // Sem isto o teclado fecharia no Enter.
                        onEditingComplete: () => vm.key('enter'),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      );

  Widget _waiting(BuildContext context, RemoteScreenViewModel vm) {
    final failure = vm.failure;
    // O fundo é sempre preto, também no tema claro.
    return Theme(
      data: linkTheme(Brightness.dark),
      child: Padding(
        padding: const EdgeInsets.all(32),
        child: Center(child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (failure == null) const CircularProgressIndicator() else const Icon(Icons.desktop_access_disabled, color: Colors.white54, size: 48),
            const SizedBox(height: 24),
            Text(
              failure == null
                  ? tr('Accept the request on ${vm.name}.', 'Aceite o pedido em ${vm.name}.')
                  : screenFailureText(failure, vm.name),
              textAlign: TextAlign.center,
              style: const TextStyle(color: Colors.white, fontSize: 16),
            ),
            const SizedBox(height: 24),
            Wrap(
              spacing: 12,
              children: [
                TextButton(onPressed: () => Navigator.pop(context), child: Text(tr('Close', 'Fechar'))),
                if (failure != null)
                  FilledButton(onPressed: vm.connect, child: Text(tr('Try again', 'Tentar de novo'))),
              ],
            ),
          ],
        )),
      ),
    );
  }

  /// A imagem. Toda a área em volta dela também vale como touchpad.
  Widget _picture(RemoteScreenViewModel vm) => LayoutBuilder(
        builder: (context, box) {
          final gestures = vm.gestures..resize(box.biggest, vm.size!.aspectRatio);
          return Listener(
            behavior: HitTestBehavior.opaque,
            onPointerDown: (e) => gestures.down(e.pointer, e.localPosition, e.timeStamp),
            onPointerMove: (e) => gestures.move(e.pointer, e.localPosition, e.timeStamp),
            onPointerUp: (e) => gestures.up(e.pointer),
            onPointerCancel: (_) => gestures.cancel(),
            child: Center(
              child: SizedBox.fromSize(
                size: gestures.area,
                child: ClipRect(
                  child: ListenableBuilder(
                    listenable: gestures,
                    builder: (context, image) => Stack(
                      fit: StackFit.expand,
                      children: [
                        Transform(
                          transform: Matrix4.identity()
                            ..translateByDouble(gestures.pan.dx, gestures.pan.dy, 0, 1)
                            ..scaleByDouble(gestures.zoom, gestures.zoom, 1, 1),
                          child: image,
                        ),
                        if (vm.control) CustomPaint(painter: _CursorPainter(gestures.cursor)),
                      ],
                    ),
                    child: vm.texture == null
                        ? null
                        : Texture(textureId: vm.texture!, filterQuality: FilterQuality.medium),
                  ),
                ),
              ),
            ),
          );
        },
      );

  void _help(BuildContext context) => unawaited(showDialog<void>(
        context: context,
        builder: (context) => AlertDialog(
          title: Text(tr('Use it as a touchpad', 'Use como um touchpad')),
          scrollable: true,
          content: Text(tr(
            'Slide a finger: moves the pointer\n'
                'Tap: click\n'
                'Tap twice: double click\n'
                'Hold, then slide: drag\n'
                'Hold and release, or tap with two fingers: right click\n'
                'Slide two fingers: scroll\n'
                'Pinch: zoom',
            'Passar o dedo: move o cursor\n'
                'Tocar: clica\n'
                'Tocar duas vezes: clique duplo\n'
                'Segurar e passar o dedo: arrasta\n'
                'Segurar e soltar, ou tocar com dois dedos: botão direito\n'
                'Passar dois dedos: rola\n'
                'Pinça: aproxima',
          )),
          actions: [TextButton(onPressed: () => Navigator.pop(context), child: const Text('OK'))],
        ),
      ));

  Widget _bar(BuildContext context, RemoteScreenViewModel vm) {
    Widget button(IconData icon, String label, VoidCallback action) =>
        IconButton(onPressed: action, icon: Icon(icon), tooltip: label, color: Colors.white70);
    return SizedBox(
      height: 44,
      child: Row(
        mainAxisAlignment: MainAxisAlignment.center,
        children: [
          button(Icons.close, tr('Close', 'Fechar'), () => Navigator.pop(context)),
          if (vm.control) ...[
            button(Icons.keyboard, tr('Keyboard', 'Teclado'), _toggleKeyboard),
            button(Icons.apps, tr('App menu', 'Menu de apps'), () => vm.key('menu')),
            TextButton(
              onPressed: () => vm.key('escape'),
              style: TextButton.styleFrom(foregroundColor: Colors.white70),
              child: const Text('Esc'),
            ),
            button(Icons.help_outline, tr('Gestures', 'Gestos'), () => _help(context)),
          ] else
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 12),
              child: Text(tr('Only viewing', 'Só vendo'), style: const TextStyle(color: Colors.white70)),
            ),
        ],
      ),
    );
  }
}

/// O cursor, desenhado aqui: responde na hora (o do vídeo chega com o atraso da
/// rede) e tem tamanho visível numa tela pequena.
class _CursorPainter extends CustomPainter {
  const _CursorPainter(this.at);

  final Offset at;

  @override
  void paint(Canvas canvas, Size size) {
    final arrow = Path()
      ..addPolygon(const [
        Offset.zero,
        Offset(0, 19),
        Offset(4.5, 15),
        Offset(7.5, 21.5),
        Offset(10.5, 20),
        Offset(7.5, 14),
        Offset(13.5, 13.5),
      ], true);
    canvas
      ..translate(at.dx, at.dy)
      ..drawPath(arrow, Paint()..color = Colors.black)
      ..drawPath(
        arrow,
        Paint()
          ..color = Colors.white
          ..style = PaintingStyle.stroke
          ..strokeJoin = StrokeJoin.round
          ..strokeWidth = 1.5,
      );
  }

  @override
  bool shouldRepaint(_CursorPainter old) => old.at != at;
}
