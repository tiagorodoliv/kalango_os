import 'dart:async';
import 'dart:math';

import '../../core/link_failure.dart';
import '../datasources/android_device_data_source.dart';
import '../datasources/ffi_link_data_source.dart';
import '../models/computer.dart';
import '../models/nearby_computer.dart';
import '../models/timeline_item.dart';

/// Número a conferir nos dois aparelhos.
typedef PairingCode = ({String name, String code});

/// O que a pessoa mandou para o app a partir de outro.
typedef Shared = ({List<String> paths, String? text, String? invite});

/// Computadores, conexões e conversas. Fonte única do estado do app; avisa por
/// [changes] e as telas releem o que mostram.
class LinkRepository {
  LinkRepository(this._link, this._device);

  final FfiLinkDataSource _link;
  final AndroidDeviceDataSource _device;

  /// Porta padrão (a mesma de `kalango_link::PORT`).
  static const port = 28740;
  static const _retry = Duration(seconds: 5);

  /// Quanto um envio espera a reconexão antes de falhar.
  static const _reconnectLimit = Duration(seconds: 10);

  final _changes = StreamController<void>.broadcast();
  final _nearby = <String, NearbyComputer>{};
  final _timelines = <String, List<TimelineItem>>{};
  final _connecting = <String>{};
  StreamSubscription<Map<dynamic, dynamic>>? _discovery;
  Timer? _timer;
  Future<void>? _opening;

  /// Algo mudou.
  Stream<void> get changes => _changes.stream;

  /// Computadores pareados.
  List<Computer> computers = const [];

  /// Código esperando a pessoa conferir, durante [pairWithCode].
  PairingCode? pairingCode;

  /// Conteúdo compartilhado esperando a pessoa escolher o computador.
  Shared? shared;

  /// O conteúdo compartilhado não pôde ser lido.
  LinkFailure? shareFailure;

  void _notify() => _changes.add(null);

  /// Computadores desconhecidos que aceitam parear agora.
  List<NearbyComputer> get pairable => [
        for (final n in _nearby.values)
          if (n.acceptsPairing && !computers.any((c) => c.id == n.id)) n,
      ];

  /// O computador com o [id], se ainda pareado.
  Computer? computer(String id) => computers.where((c) => c.id == id).firstOrNull;

  /// Conversa com o computador, da mais antiga para a mais nova.
  List<TimelineItem> timeline(String id) => _timelines.putIfAbsent(id, () => []);

  /// Abre o núcleo (uma vez) e começa a procurar e conectar.
  Future<void> start() async {
    final again = _opening != null;
    await (_opening ??= _open());
    if (again) {
      // Fora da tela o Android corta as conexões sem avisar.
      await _link.call('check');
      await _reload();
    }
    _discovery ??= _device.discover().listen(_onNearby, onError: (_) => _discovery = null);
    _timer ??= Timer.periodic(_retry, (_) => _connectAll());
    await _connectAll();
  }

  /// Para de procurar (o app saiu da tela). As conexões abertas ficam, para um
  /// envio terminar; o sistema as derruba se suspender o app.
  Future<void> stop() async {
    _timer?.cancel();
    _timer = null;
    await _discovery?.cancel();
    _discovery = null;
    _nearby.clear();
  }

  Future<void> _open() async {
    _link.events.listen(_onEvent);
    _device.onShared(() => unawaited(_takeShared()));
    final info = await _device.info();
    await _link.call('open', {
      'dir': info['data'],
      'downloads': info['incoming'],
      'name': info['name'],
      'platform': 'android',
    });
    await _reload();
    await _takeShared();
  }

  Future<void> _reload() async {
    final list = await _link.call('peers') as List<dynamic>;
    computers = [for (final c in list) Computer.fromJson(c as Map<String, dynamic>)]
      ..sort((a, b) => a.name.toLowerCase().compareTo(b.name.toLowerCase()));
    _notify();
  }

  // ------------------------------------------------------------- conectar

  void _onNearby(Map<dynamic, dynamic> event) {
    if (event['lost'] case final String name) {
      _nearby.remove(name);
    } else {
      final name = event['found'] as String;
      _nearby[name] =
          NearbyComputer(name: name, id: event['id'] as String?, address: event['address'] as String);
      unawaited(_connectAll());
    }
    _notify();
  }

  /// Conecta aos pareados que estão ao alcance.
  Future<void> _connectAll() => Future.wait([
        for (final c in computers)
          if (!c.connected && _connecting.add(c.id)) _connect(c),
      ]);

  Future<bool> _connect(Computer computer) async {
    final found = _nearby.values.where((n) => n.id == computer.id).firstOrNull;
    final last = computer.lastAddress;
    final address = found?.address ??
        (last == null ? null : (last.contains(':') ? '[$last]:$port' : '$last:$port'));
    try {
      if (address == null) return false;
      await _link.call('connect', {'peer': computer.id, 'address': address});
      return true;
    } on LinkFailure {
      // Fora de alcance: a próxima volta tenta de novo.
      return false;
    } finally {
      _connecting.remove(computer.id);
    }
  }

  /// Tenta conectar até dar certo ou passar [_reconnectLimit]. O endereço pode
  /// só aparecer depois que a busca na rede recomeça.
  Future<bool> _reconnect(String id) async {
    final clock = Stopwatch()..start();
    while (clock.elapsed < _reconnectLimit) {
      final target = computer(id);
      if (target == null) return false;
      if (_connecting.add(id) && await _connect(target)) return true;
      await Future<void>.delayed(const Duration(milliseconds: 300));
    }
    return false;
  }

  // -------------------------------------------------------------- parear

  /// Pareia por código com um computador da lista ou um endereço digitado. O
  /// número aparece em [pairingCode]; responder com [answerPairing].
  Future<Computer> pairWithCode(String address) async {
    final withPort = address.contains(':') ? address : '$address:$port';
    try {
      return await _paired(await _link.call('pair-code', {'address': withPort}));
    } finally {
      pairingCode = null;
      _notify();
    }
  }

  Future<void> answerPairing({required bool same}) => _link.call('answer', {'id': 'pairing', 'yes': same});

  /// Nome do computador de um convite, para perguntar antes de conectar.
  Future<String> readInvite(String url) async {
    try {
      final invite = await _link.call('read-invite', {'url': url}) as Map<String, dynamic>;
      return invite['name'] as String;
    } on LinkFailure {
      throw const LinkFailure('invite');
    }
  }

  Future<Computer> pairWithInvite(String url) async => _paired(await _link.call('pair-invite', {'url': url}));

  Future<Computer> _paired(dynamic json) async {
    final computer = Computer.fromJson(json as Map<String, dynamic>);
    await _reload();
    unawaited(_connectAll());
    return computer;
  }

  /// Diz se o computador é da própria pessoa.
  Future<void> setMine(String id, {required bool mine}) async {
    await _link.call('mine', {'peer': id, 'mine': mine});
    await _reload();
  }

  Future<void> forget(String id) async {
    await _link.call('forget', {'peer': id});
    _timelines.remove(id);
    await _reload();
  }

  // -------------------------------------------------- mensagens e arquivos

  static String _newId() {
    final random = Random.secure();
    return [for (var i = 0; i < 16; i++) random.nextInt(256).toRadixString(16).padLeft(2, '0')].join();
  }

  Future<void> sendText(String id, String body) async {
    final item =
        TimelineItem.text(id: _newId(), outgoing: true, text: body, status: ItemStatus.active);
    timeline(id).add(item);
    await _follow(
      id,
      item,
      () => _link.call('text', {
        'peer': id,
        'id': item.id,
        'body': body,
        'time': DateTime.now().millisecondsSinceEpoch ~/ 1000,
      }),
    );
  }

  /// Abre o seletor de arquivos e envia o que for escolhido.
  Future<void> pickAndSend(String id) async {
    final paths = await _device.pick();
    if (paths.isNotEmpty) await sendFiles(id, paths);
  }

  /// Envia cópias feitas pelo app e as apaga no fim.
  Future<void> sendFiles(String id, List<String> paths) async {
    final item = TimelineItem.files(
      id: _newId(),
      outgoing: true,
      files: [for (final p in paths) p.split('/').last],
      total: 0,
      status: ItemStatus.waiting,
    );
    timeline(id).add(item);
    await _follow(id, item, () => _link.call('send', {'peer': id, 'id': item.id, 'paths': paths}));
    await _device.discard(paths);
  }

  /// Executa o envio e registra o resultado. O Android corta a conexão de um
  /// app fora da tela (até enquanto a pessoa escolhe um arquivo): se a queda só
  /// apareceu agora, reconecta e tenta mais uma vez, desde que nada tenha ido.
  Future<void> _follow(String peer, TimelineItem item, Future<dynamic> Function() work) async {
    _notify();
    try {
      try {
        await work();
      } on LinkFailure catch (e) {
        final dropped = e.code == 'network' || e.code == 'closed';
        if (!dropped || item.done > 0 || !await _reconnect(peer)) rethrow;
        await work();
      }
      item.status = ItemStatus.done;
    } on LinkFailure catch (e) {
      item
        ..status = ItemStatus.failed
        ..failure = e;
    }
    _notify();
  }

  Future<void> cancel(TimelineItem item) => _link.call('cancel', {'id': item.id});

  /// Responde a uma oferta de arquivos.
  Future<void> answerOffer(TimelineItem item, {required bool accept}) async {
    item.asking = false;
    _notify();
    await _link.call('answer', {'id': item.id, 'yes': accept});
  }

  Future<bool> open(String uri) => _device.open(uri);

  // -------------------------------------------------------- compartilhar

  Future<void> _takeShared() async {
    final data = await _device.takeShared();
    if (data == null) return;
    final content = (
      paths: (data['paths'] as List<dynamic>? ?? []).cast<String>(),
      text: data['text'] as String?,
      invite: data['invite'] as String?,
    );
    final empty = content.paths.isEmpty && content.text == null && content.invite == null;
    shared = empty ? null : content;
    shareFailure = empty && data['failed'] == true ? const LinkFailure('files') : null;
    _notify();
  }

  /// Manda o conteúdo compartilhado para o computador.
  Future<void> sendShared(String id) async {
    final content = shared;
    shared = null;
    if (content == null) return;
    if (content.paths.isNotEmpty) return sendFiles(id, content.paths);
    if (content.text case final text?) return sendText(id, text);
  }

  Future<void> dropShared() async {
    final paths = shared?.paths ?? const [];
    shared = null;
    _notify();
    if (paths.isNotEmpty) await _device.discard(paths);
  }

  // ------------------------------------------------------------- avisos

  TimelineItem? _item(Map<String, dynamic> event) =>
      timeline(event['peer'] as String).where((i) => i.id == event['id']).firstOrNull;

  void _onEvent(Map<String, dynamic> event) {
    switch (event['e']) {
      case 'connected' || 'disconnected':
        unawaited(_reload());
      case 'forgotten':
        _timelines.remove(event['peer']);
        unawaited(_reload());
      case 'code':
        pairingCode = (name: event['name'] as String, code: event['code'] as String);
      case 'text':
        // Reenviada depois de uma queda, a mensagem traz o mesmo id.
        if (_item(event) != null) return;
        timeline(event['peer'] as String).add(TimelineItem.text(
          id: event['id'] as String,
          outgoing: false,
          text: event['body'] as String,
          status: ItemStatus.done,
        ));
      case 'offer':
        final files = (event['files'] as List<dynamic>).cast<Map<String, dynamic>>();
        final item = TimelineItem.files(
          id: event['id'] as String,
          outgoing: false,
          files: [for (final f in files) f['name'] as String],
          total: event['total'] as int,
          status: ItemStatus.waiting,
        )
          ..asking = event['ask'] as bool
          ..runsCode = files.any((f) => f['runsCode'] == true);
        timeline(event['peer'] as String).add(item);
      case 'progress':
        final item = _item(event);
        if (item == null || item.status == ItemStatus.done) return;
        item
          ..status = ItemStatus.active
          ..done = event['done'] as int
          ..total = event['total'] as int;
      case 'question-closed':
        if (event['id'] == 'pairing') {
          pairingCode = null;
        } else {
          for (final item in _timelines.values.expand((t) => t)) {
            if (item.id == event['id']) item.asking = false;
          }
        }
      case 'received':
        unawaited(_onReceived(event));
        return;
      default:
        return;
    }
    _notify();
  }

  /// Leva os arquivos recebidos para os Downloads do celular.
  Future<void> _onReceived(Map<String, dynamic> event) async {
    final item = _item(event);
    final uris = <String>[];
    var error = event['error'] as String?;
    for (final path in (event['saved'] as List<dynamic>).cast<String>()) {
      try {
        uris.add(await _device.publish(path));
      } on LinkFailure catch (e) {
        error ??= e.code;
      }
    }
    item
      ?..asking = false
      ..uris = uris
      ..status = error == null ? ItemStatus.done : ItemStatus.failed
      ..failure = error == null ? null : LinkFailure(error);
    _notify();
  }
}
