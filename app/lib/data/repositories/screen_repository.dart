import 'dart:async';
import 'dart:convert';
import 'dart:ui';

import '../../core/link_failure.dart';
import '../datasources/ffi_link_data_source.dart';
import '../datasources/screen_data_source.dart';

/// Um computador quer ver esta tela.
typedef ScreenAsk = ({String id, String peer, bool control});

/// Toque num ponto da imagem, de 0 a 1.
enum TouchPhase { down, move, up }

/// A tela remota nos dois sentidos: ver um computador e mostrar este celular.
class ScreenRepository {
  ScreenRepository(this._link, this._screen);

  final FfiLinkDataSource _link;
  final ScreenDataSource _screen;
  final _changes = StreamController<void>.broadcast();
  bool _started = false;

  /// Algo mudou.
  Stream<void> get changes => _changes.stream;

  // Ver um computador.

  /// Textura com a imagem; nula sem sessão.
  int? texture;

  /// Tamanho da imagem; nulo até ela começar.
  Size? size;

  /// O computador aceita toques e teclas.
  bool control = false;

  /// Por que a última sessão terminou.
  LinkFailure? failure;

  // Mostrar este celular.

  /// Pedido esperando a pessoa.
  ScreenAsk? ask;

  /// Computador que está vendo esta tela.
  String? watcher;

  /// O computador que vê também pode controlar.
  bool watcherControls = false;

  void _notify() => _changes.add(null);

  /// Começa a ouvir os pedidos.
  void start() {
    if (_started) return;
    _started = true;
    _link.events.listen(_onEvent);
    _screen.listen(
      state: _onState,
      control: ({required on}) {
        watcherControls = on;
        _notify();
      },
    );
  }

  // ------------------------------------------------------------------ ver

  int _view = 0;

  /// Mostra a tela do computador até ele encerrar ou [leave]; o resultado fica
  /// em [failure].
  Future<void> view(String peer) async {
    final number = ++_view;
    failure = null;
    size = null;
    control = false;
    try {
      final opened = await _screen.view();
      texture = opened.texture;
      _notify();
      await _link.call('screen-view', {'peer': peer, 'id': 'screen-$number', 'fd': opened.fd, 'control': true});
      if (number == _view) failure = const LinkFailure('ended');
    } on LinkFailure catch (e) {
      // Encerrado do outro lado, ou por este (que já não olha).
      if (number == _view) failure = e.code == 'cancelled' ? const LinkFailure('ended') : e;
    }
    if (number == _view) {
      texture = null;
      size = null;
    }
    _notify();
  }

  /// Fecha a imagem.
  Future<void> leave() async {
    _view++;
    texture = null;
    size = null;
    await _screen.leave();
  }

  void _onState(String json) {
    final state = jsonDecode(json) as Map<String, dynamic>;
    switch (state['c']) {
      case 'start':
        control = state['control'] as bool;
      case 'size':
        size = Size((state['width'] as int).toDouble(), (state['height'] as int).toDouble());
      default:
        return;
    }
    _notify();
  }

  void _input(Map<String, Object> input) {
    if (control) unawaited(_screen.input(jsonEncode({'c': 'input', ...input})));
  }

  static double _unit(double v) => v.clamp(0, 1).toDouble();

  void touch(TouchPhase phase, Offset at) =>
      _input({'i': 'touch', 'phase': phase.name, 'x': _unit(at.dx), 'y': _unit(at.dy)});

  /// Botão direito.
  void secondary(Offset at) => _input({'i': 'secondary', 'x': _unit(at.dx), 'y': _unit(at.dy)});

  /// Rola [by] (em frações da imagem; positivo = para baixo).
  void scroll(Offset at, Offset by) => _input({
        'i': 'scroll',
        'x': _unit(at.dx),
        'y': _unit(at.dy),
        'dx': by.dx,
        'dy': by.dy,
      });

  void type(String text) => _input({'i': 'text', 'text': text});

  /// Tecla sem letra (nomes em `docs/dispositivos.md`).
  void key(String name) => _input({'i': 'key', 'key': name});

  // -------------------------------------------------------------- mostrar

  /// Avisa fora do app que [name] espera a resposta a [ask].
  Future<void> noticeAsk(String name) => _screen.asked(name);

  Future<void> hideNotice() => _screen.askClosed();

  Future<bool> controlActive() => _screen.controlActive();

  Future<void> openControlSettings() => _screen.openControlSettings();

  /// Responde a [ask]; [name] aparece no aviso do sistema. `true` se a tela
  /// começou a ser mostrada.
  Future<bool> answer({required bool accept, String name = ''}) async {
    final request = ask;
    if (request == null) return false;
    ask = null;
    _notify();
    final fd = accept ? await _screen.share(name) : null;
    if (fd != null) {
      watcher = request.peer;
      watcherControls = await _screen.controlActive();
    }
    await _link.call('screen-answer', {'id': request.id, 'fd': fd, 'control': request.control});
    _notify();
    return fd != null;
  }

  Future<void> stop() async {
    await _link.call('screen-stop');
    await _screen.stop();
  }

  void _onEvent(Map<String, dynamic> event) {
    switch (event['e']) {
      case 'screen-ask':
        ask = (id: event['id'] as String, peer: event['peer'] as String, control: event['control'] as bool);
      case 'screen-ended':
        ask = null;
        watcher = null;
      default:
        return;
    }
    _notify();
  }
}
