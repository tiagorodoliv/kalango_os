import 'dart:async';
import 'dart:math';
import 'dart:ui';

import 'package:flutter/foundation.dart';

import '../../../data/repositories/screen_repository.dart';

/// Faz da tela do celular o touchpad de um computador: passar o dedo move o
/// cursor (de onde ele está, não para baixo do dedo) e um toque clica nele.
///
/// - dois toques: clique duplo; toque e, sem demora, arraste: arrasta;
/// - segurar: soltando é o botão direito, movendo arrasta;
/// - dois dedos: um toque é o botão direito, mover rola, a pinça aproxima. A
///   imagem ampliada acompanha o cursor.
///
/// Só vendo (sem controle), os dedos movem a imagem ampliada. Avisa quem ouve
/// quando muda [zoom], [pan] ou [cursor].
class RemoteGestures extends ChangeNotifier {
  RemoteGestures(this._screen, {required this.onHold});

  final ScreenRepository _screen;

  /// Segurou o bastante: já pode arrastar ou soltar.
  final void Function() onHold;

  static const _slop = 6.0;
  static const _holdTime = Duration(milliseconds: 500);

  /// Quanto um toque espera por outro antes de soltar o botão. Arrastar logo
  /// depois do toque usa o mesmo aperto: dois apertos seriam um clique duplo,
  /// que maximiza a janela em vez de movê-la.
  static const _tapTime = Duration(milliseconds: 200);
  static const _maxZoom = 5.0;

  /// Borda da área em que a imagem ampliada começa a acompanhar o cursor.
  static const _edge = 0.15;

  /// Tamanho da imagem na tela, sem zoom.
  Size area = Size.zero;

  /// Canto da imagem dentro da área que recebe os dedos.
  Offset _origin = Offset.zero;
  double zoom = 1;

  /// Deslocamento da imagem ampliada, em pontos (nunca positivo).
  Offset pan = Offset.zero;

  /// O cursor na imagem, de 0 a 1.
  Offset _cursor = const Offset(0.5, 0.5);

  /// O cursor em pontos, sobre a imagem já ampliada.
  Offset get cursor => pan + Offset(_cursor.dx * area.width, _cursor.dy * area.height) * zoom;

  final _fingers = <int, Offset>{};
  Timer? _hold;
  Timer? _release;
  bool _pressed = false;
  Offset _start = Offset.zero;
  Duration _last = Duration.zero;
  _Mode _mode = _Mode.none;
  double _spread = 0;
  Offset _center = Offset.zero;

  void down(int finger, Offset at, Duration time) {
    _fingers[finger] = at;
    _last = time;
    _hold?.cancel();
    if (_fingers.length == 1) {
      _start = at;
      if (_release?.isActive ?? false) {
        // O botão do toque anterior segue apertado, à espera deste dedo.
        _release!.cancel();
        _mode = _Mode.again;
        return;
      }
      _mode = _Mode.pressing;
      _hold = Timer(_holdTime, () {
        if (!_screen.control) return;
        _mode = _Mode.held;
        onHold();
      });
      return;
    }
    _button(down: false);
    // Um segundo dedo depois de já ter movido o cursor não é um toque de dois.
    final fresh = _mode == _Mode.pressing || _mode == _Mode.again;
    _mode = _fingers.length > 2 ? _Mode.done : (fresh ? _Mode.two : _Mode.twoLate);
    _measure();
  }

  void move(int finger, Offset at, Duration time) {
    final before = _fingers[finger];
    if (before == null) return;
    _fingers[finger] = at;
    switch (_mode) {
      case _Mode.pressing || _Mode.held || _Mode.again when (at - _start).distance > _slop:
        _hold?.cancel();
        if (_mode != _Mode.pressing) _button(down: true);
        _mode = _Mode.moving;
        _last = time;
      case _Mode.moving:
        if (_screen.control) {
          _moveCursor(at - before, time - _last);
        } else {
          pan += at - before;
          _keepInside();
          notifyListeners();
        }
        _last = time;
      case _Mode.two || _Mode.twoLate:
        // Só decide entre rolar e aproximar depois de um movimento claro.
        final (spread, center) = _current();
        if ((spread - _spread).abs() > 3 * _slop) {
          _mode = _Mode.zooming;
          _measure();
        } else if ((center - _center).distance > 1.5 * _slop) {
          _mode = _screen.control ? _Mode.scrolling : _Mode.zooming;
          _measure();
        }
      case _Mode.scrolling:
        final old = _center;
        _measure();
        // O conteúdo acompanha os dedos: descer os dedos rola para cima.
        final by = old - _center;
        _screen.scroll(_cursor, Offset(by.dx / area.width, by.dy / area.height));
      case _Mode.zooming:
        final (spread, center) = (_spread, _center);
        _measure();
        final next = (zoom * _spread / max(spread, 1)).clamp(1.0, _maxZoom);
        // O ponto entre os dedos fica no lugar.
        pan = (_center - _origin) - (center - _origin - pan) * (next / zoom);
        zoom = next;
        _keepInside();
        notifyListeners();
      default:
        break;
    }
  }

  void up(int finger) {
    if (_fingers.remove(finger) == null) return;
    _hold?.cancel();
    switch (_mode) {
      case _Mode.pressing:
        _button(down: true);
        _release = Timer(_tapTime, () => _button(down: false));
      case _Mode.again:
        _button(down: false);
        _button(down: true);
        _button(down: false);
      case _Mode.held || _Mode.two:
        _screen.secondary(_cursor);
      default:
        _button(down: false);
    }
    // O dedo que sobra de dois não move nem clica.
    _mode = _fingers.isEmpty ? _Mode.none : _Mode.done;
  }

  /// O sistema tomou o toque, ou a tela fechou.
  void cancel() {
    _hold?.cancel();
    _release?.cancel();
    _button(down: false);
    _fingers.clear();
    _mode = _Mode.none;
  }

  /// A área que recebe os dedos ([space]) ou a proporção da imagem mudou
  /// (celular girou, teclado abriu). Não avisa: é chamado ao desenhar.
  void resize(Size space, double aspect) {
    final size = space.width / space.height > aspect
        ? Size(space.height * aspect, space.height)
        : Size(space.width, space.width / aspect);
    _origin = Offset(space.width - size.width, space.height - size.height) / 2;
    if (size == area) return;
    area = size;
    _follow();
  }

  @override
  void dispose() {
    cancel();
    super.dispose();
  }

  /// Aperta ou solta o botão esquerdo no cursor.
  void _button({required bool down}) {
    _release?.cancel();
    if (_pressed == down) return;
    _pressed = down;
    _screen.touch(down ? TouchPhase.down : TouchPhase.up, _cursor);
  }

  /// Devagar o cursor anda como o dedo, para acertar botões pequenos; depressa
  /// anda até o triplo, para atravessar a tela sem levantar o dedo.
  void _moveCursor(Offset by, Duration time) {
    final speed = by.distance / max(time.inMicroseconds / 1000, 1);
    final step = by * (1 + 2 * ((speed - 0.1) / 0.9).clamp(0.0, 1.0)) / zoom;
    _cursor = Offset(
      (_cursor.dx + step.dx / area.width).clamp(0.0, 1.0),
      (_cursor.dy + step.dy / area.height).clamp(0.0, 1.0),
    );
    _screen.touch(TouchPhase.move, _cursor);
    _follow();
    notifyListeners();
  }

  /// Move a imagem ampliada para o cursor não sair da vista.
  void _follow() {
    double shift(double at, double length) => at.clamp(length * _edge, length * (1 - _edge)) - at;
    if (_screen.control) pan += Offset(shift(cursor.dx, area.width), shift(cursor.dy, area.height));
    _keepInside();
  }

  (double, Offset) _current() {
    final [a, b, ...] = _fingers.values.toList();
    return ((a - b).distance, (a + b) / 2);
  }

  void _measure() {
    if (_fingers.length < 2) return;
    final (spread, center) = _current();
    _spread = spread;
    _center = center;
  }

  void _keepInside() {
    pan = Offset(
      pan.dx.clamp(area.width * (1 - zoom), 0),
      pan.dy.clamp(area.height * (1 - zoom), 0),
    );
  }
}

enum _Mode { none, pressing, again, held, moving, two, twoLate, scrolling, zooming, done }
