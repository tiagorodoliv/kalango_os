import 'dart:async';
import 'dart:ui';

import 'package:flutter/foundation.dart';

import '../../../core/link_failure.dart';
import '../../../data/repositories/link_repository.dart';
import '../../../data/repositories/screen_repository.dart';
import 'remote_gestures.dart';

/// A tela de um computador, vista e controlada daqui.
class RemoteScreenViewModel extends ChangeNotifier {
  RemoteScreenViewModel(this._screen, LinkRepository link, this.id, {required void Function() onHold})
      : name = link.computer(id)?.name ?? '' {
    gestures = RemoteGestures(_screen, onView: notifyListeners, onHold: onHold);
    _subscription = _screen.changes.listen((_) => notifyListeners());
    connect();
  }

  final ScreenRepository _screen;
  final String id;
  final String name;
  late final RemoteGestures gestures;
  late final StreamSubscription<void> _subscription;

  int? get texture => _screen.texture;
  Size? get size => _screen.size;
  bool get control => _screen.control;
  LinkFailure? get failure => _screen.failure;

  void connect() {
    unawaited(_screen.view(id));
    notifyListeners();
  }

  void key(String name) => _screen.key(name);

  /// Texto do campo escondido antes de cada edição: o que falta foi apagado, o
  /// que sobra foi escrito. Os espaços do começo dão o que apagar.
  static const blank = '                                                                ';
  String _typed = blank;

  /// O campo escondido mudou; devolve `true` se ele deve voltar a [blank].
  bool edited(String text) {
    var same = 0;
    while (same < text.length && same < _typed.length && text[same] == _typed[same]) {
      same++;
    }
    for (var i = same; i < _typed.length; i++) {
      key('backspace');
    }
    if (same < text.length) _screen.type(text.substring(same));
    final reset = text.length < 16 || text.length > 600;
    _typed = reset ? blank : text;
    return reset;
  }

  @override
  void dispose() {
    gestures.cancel();
    unawaited(_subscription.cancel());
    unawaited(_screen.leave());
    super.dispose();
  }
}
