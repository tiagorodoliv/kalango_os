import 'dart:async';
import 'dart:math';
import 'dart:ui';

import '../../../data/repositories/screen_repository.dart';

/// Transforma os dedos em mouse, sobre a tela de um computador:
/// um toque clica, segurar é o botão direito, arrastar arrasta, dois dedos
/// rolam e a pinça aproxima (aí dois dedos movem a imagem ampliada).
///
/// As posições chegam em pontos da área da imagem ([area]); [zoom] e [pan]
/// dizem como desenhá-la.
class RemoteGestures {
  RemoteGestures(this._screen, {required this.onView, required this.onHold});

  final ScreenRepository _screen;

  /// Mudou [zoom] ou [pan].
  final void Function() onView;

  /// Segurou: o botão direito foi apertado.
  final void Function() onHold;

  static const _slop = 10.0;
  static const _holdTime = Duration(milliseconds: 500);
  static const _maxZoom = 5.0;

  /// Tamanho da imagem na tela, sem zoom.
  Size area = Size.zero;
  double zoom = 1;

  /// Deslocamento da imagem ampliada, em pontos (nunca positivo).
  Offset pan = Offset.zero;

  final _fingers = <int, Offset>{};
  Timer? _hold;
  Offset _start = Offset.zero;
  _Mode _mode = _Mode.none;
  double _spread = 0;
  Offset _center = Offset.zero;

  /// Posição na imagem, de 0 a 1.
  Offset _toImage(Offset p) {
    final at = (p - pan) / zoom;
    return Offset(at.dx / area.width, at.dy / area.height);
  }

  void down(int finger, Offset at) {
    _fingers[finger] = at;
    if (_fingers.length == 1) {
      _start = at;
      _mode = _Mode.pressing;
      _hold = Timer(_holdTime, () {
        if (_mode != _Mode.pressing) return;
        _mode = _Mode.done;
        _screen.secondary(_toImage(_start));
        onHold();
      });
      return;
    }
    _hold?.cancel();
    if (_mode == _Mode.dragging) _screen.touch(TouchPhase.up, _toImage(_start));
    _mode = _fingers.length == 2 ? _Mode.two : _Mode.done;
    _measure();
  }

  void move(int finger, Offset at) {
    if (!_fingers.containsKey(finger)) return;
    _fingers[finger] = at;
    switch (_mode) {
      case _Mode.pressing when (at - _start).distance > _slop:
        _hold?.cancel();
        _mode = _Mode.dragging;
        _screen
          ..touch(TouchPhase.down, _toImage(_start))
          ..touch(TouchPhase.move, _toImage(at));
        _start = at;
      case _Mode.dragging:
        _screen.touch(TouchPhase.move, _toImage(at));
        _start = at;
      case _Mode.two:
        // Só decide entre rolar e aproximar depois de um movimento claro.
        final (spread, center) = (_spread, _center);
        final (newSpread, newCenter) = _current();
        if ((newSpread - spread).abs() > 2 * _slop) {
          _mode = _Mode.zooming;
          _measure();
        } else if ((newCenter - center).distance > _slop) {
          _mode = zoom > 1 ? _Mode.zooming : _Mode.scrolling;
          _measure();
        }
      case _Mode.scrolling:
        final old = _center;
        _measure();
        // O conteúdo acompanha os dedos: descer os dedos rola para cima.
        final by = old - _center;
        _screen.scroll(_toImage(_center), Offset(by.dx / area.width, by.dy / area.height));
      case _Mode.zooming:
        final (spread, center) = (_spread, _center);
        _measure();
        final next = (zoom * _spread / max(spread, 1)).clamp(1.0, _maxZoom);
        // O ponto entre os dedos fica no lugar.
        pan = _center - (center - pan) * (next / zoom);
        zoom = next;
        _keepInside();
        onView();
      default:
        break;
    }
  }

  void up(int finger, Offset at) {
    if (_fingers.remove(finger) == null) return;
    _hold?.cancel();
    if (_mode == _Mode.pressing) {
      _screen
        ..touch(TouchPhase.down, _toImage(_start))
        ..touch(TouchPhase.up, _toImage(_start));
    } else if (_mode == _Mode.dragging) {
      _screen.touch(TouchPhase.up, _toImage(at));
    }
    // O dedo que sobra de dois não vira um toque.
    _mode = _fingers.isEmpty ? _Mode.none : _Mode.done;
  }

  /// O sistema tomou o toque, ou a tela fechou.
  void cancel() {
    _hold?.cancel();
    if (_mode == _Mode.dragging) _screen.touch(TouchPhase.up, _toImage(_start));
    _fingers.clear();
    _mode = _Mode.none;
  }

  /// A área mudou (celular girou, teclado abriu).
  void resize(Size size) {
    if (size == area) return;
    area = size;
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

enum _Mode { none, pressing, dragging, two, scrolling, zooming, done }
