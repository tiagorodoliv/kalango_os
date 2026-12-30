import 'dart:async';
import 'dart:convert';
import 'dart:ffi';
import 'dart:isolate';

import 'package:ffi/ffi.dart';

import '../../core/link_failure.dart';

typedef _CallC = Pointer<Utf8> Function(Pointer<Utf8>);
typedef _ListenC = Uint32 Function();
typedef _ListenDart = int Function();
typedef _NextC = Pointer<Utf8> Function(Uint32, Uint32);
typedef _NextDart = Pointer<Utf8> Function(int, int);
typedef _FreeC = Void Function(Pointer<Utf8>);
typedef _FreeDart = void Function(Pointer<Utf8>);

/// Funções de `link/ffi`. O estado é do processo, então cada isolate pode abrir
/// a sua cópia destas referências.
class _Native {
  _Native() : this._(DynamicLibrary.open('libkalango_link_ffi.so'));

  _Native._(DynamicLibrary lib)
      : call = lib.lookupFunction<_CallC, _CallC>('kl_call'),
        listen = lib.lookupFunction<_ListenC, _ListenDart>('kl_listen'),
        next = lib.lookupFunction<_NextC, _NextDart>('kl_next_event'),
        free = lib.lookupFunction<_FreeC, _FreeDart>('kl_free');

  final _CallC call;
  final _ListenDart listen;
  final _NextDart next;
  final _FreeDart free;

  /// Copia e libera um texto do núcleo.
  String? take(Pointer<Utf8> text) {
    if (text == nullptr) return null;
    final copy = text.toDartString();
    free(text);
    return copy;
  }
}

String _call(String request) {
  final native = _Native();
  final text = request.toNativeUtf8();
  try {
    return native.take(native.call(text))!;
  } finally {
    malloc.free(text);
  }
}

void _listen(SendPort port) {
  final native = _Native();
  final listener = native.listen();
  while (true) {
    final event = native.take(native.next(listener, 1000));
    // O Android recriou a tela: quem escuta agora é a nova.
    if (event == '{"e":"stop"}') return;
    if (event != null) port.send(event);
  }
}

/// O núcleo em Rust, que cuida do protocolo e da segurança.
class FfiLinkDataSource {
  Stream<Map<String, dynamic>>? _events;

  /// Avisos do núcleo (`{"e": ...}`); a escuta vive enquanto a tela viver.
  Stream<Map<String, dynamic>> get events => _events ??= _start();

  Stream<Map<String, dynamic>> _start() {
    final port = ReceivePort();
    unawaited(Isolate.spawn(_listen, port.sendPort));
    return port.map((e) => jsonDecode(e as String) as Map<String, dynamic>).asBroadcastStream();
  }

  /// Faz um pedido fora da thread da interface; lança [LinkFailure].
  Future<dynamic> call(String op, [Map<String, dynamic> arguments = const {}]) async {
    final request = jsonEncode({'op': op, ...arguments});
    final answer = jsonDecode(await Isolate.run(() => _call(request))) as Map<String, dynamic>;
    if (answer['error'] case final String code) {
      throw LinkFailure(code, answer['detail'] as String? ?? '');
    }
    return answer['ok'];
  }
}
