import 'package:flutter/services.dart';

import '../../core/link_failure.dart';

/// Vídeo e captura da tela remota (ver `Screens.kt`).
class ScreenDataSource {
  static const _channel = MethodChannel('kalangos/screen');

  Future<T?> _invoke<T>(String method, [Object? arguments]) async {
    try {
      return await _channel.invokeMethod<T>(method, arguments);
    } on PlatformException catch (e) {
      throw LinkFailure('internal', e.message ?? '');
    }
  }

  /// Prepara a imagem de um computador: textura do Flutter e a ponta do núcleo.
  Future<({int texture, int fd})> view() async {
    final opened = (await _channel.invokeMapMethod<String, int>('view'))!;
    return (texture: opened['texture']!, fd: opened['fd']!);
  }

  /// Manda um toque ou tecla (JSON de `Control::Input`).
  Future<void> input(String json) => _invoke('input', json);

  /// Fecha a imagem de [view].
  Future<void> leave() => _invoke('leave');

  /// Pede ao sistema para mostrar a tela deste celular a [name]; devolve a
  /// ponta do núcleo, ou nulo se a pessoa recusou.
  Future<int?> share(String name) => _invoke('share', name);

  Future<void> stop() => _invoke('stop');

  /// [name] quer ver esta tela: notificação, se o app não está à vista.
  Future<void> asked(String name) => _invoke('asked', name);

  /// O pedido foi respondido ou acabou.
  Future<void> askClosed() => _invoke('askClosed');

  /// O controle está ligado na Acessibilidade do Android.
  Future<bool> controlActive() async => await _invoke<bool>('controlActive') ?? false;

  Future<void> openControlSettings() => _invoke('openControlSettings');

  /// [state] recebe os avisos da imagem (`start`, `size`, `end`); [control], a
  /// Acessibilidade ligada ou desligada durante a captura.
  void listen({required void Function(String json) state, required void Function({required bool on}) control}) =>
      _channel.setMethodCallHandler((call) async {
        switch (call.method) {
          case 'state':
            state(call.arguments as String);
          case 'control':
            control(on: call.arguments as bool);
        }
      });
}
