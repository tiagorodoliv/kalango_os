import 'package:flutter/services.dart';

import '../../core/link_failure.dart';

/// O que só o sistema do celular faz (ver `MainActivity.kt` e `Discovery.kt`).
class AndroidDeviceDataSource {
  static const _device = MethodChannel('kalangos/device');
  static const _discovery = EventChannel('kalangos/discovery');

  Future<T?> _invoke<T>(String method, [Object? arguments]) async {
    try {
      return await _device.invokeMethod<T>(method, arguments);
    } on PlatformException catch (e) {
      throw LinkFailure('files', e.message ?? '');
    }
  }

  /// Nome do celular e pastas do app: `name`, `data` e `incoming`.
  Future<Map<String, String>> info() async => (await _device.invokeMapMethod<String, String>('info'))!;

  /// Computadores que aparecem (`found`, `id`, `address`) e somem (`lost`).
  Stream<Map<dynamic, dynamic>> discover() => _discovery.receiveBroadcastStream().cast();

  /// Deixa a pessoa escolher arquivos; devolve cópias dentro do app.
  Future<List<String>> pick() async => (await _invoke<List<dynamic>>('pick') ?? []).cast();

  /// Apaga as cópias feitas por [pick].
  Future<void> discard(List<String> paths) => _invoke('discard', paths);

  /// Move um arquivo recebido para os Downloads do celular.
  Future<String> publish(String path) async => (await _invoke<String>('publish', path))!;

  /// Abre um arquivo publicado; `false` se nenhum app o abre.
  Future<bool> open(String uri) async => await _invoke<bool>('open', uri) ?? false;

  /// O que veio da folha de compartilhar (`paths`, `text`) ou do QR (`invite`).
  Future<Map<dynamic, dynamic>?> takeShared() => _invoke('takeShared');

  /// Chamado quando há algo novo para [takeShared].
  void onShared(void Function() callback) => _device.setMethodCallHandler((call) async {
        if (call.method == 'shared') callback();
      });
}
