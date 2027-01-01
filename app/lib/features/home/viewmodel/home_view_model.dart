import 'dart:async';

import 'package:flutter/foundation.dart';

import '../../../core/link_failure.dart';
import '../../../data/models/computer.dart';
import '../../../data/models/nearby_computer.dart';
import '../../../data/repositories/link_repository.dart';
import '../../../data/repositories/screen_repository.dart';

/// Início: computadores pareados, os que aceitam parear e o conteúdo vindo da
/// folha de compartilhar.
class HomeViewModel extends ChangeNotifier {
  HomeViewModel(this._repository, this._screen) {
    _subscriptions = [
      _repository.changes.listen((_) => notifyListeners()),
      _screen.changes.listen((_) {
        _noticeAsk();
        notifyListeners();
      }),
    ];
  }

  final LinkRepository _repository;
  final ScreenRepository _screen;
  late final List<StreamSubscription<void>> _subscriptions;
  bool _disposed = false;

  /// O núcleo ainda está abrindo.
  bool opening = true;

  /// Computador sendo pareado (nome ou endereço), ou nulo.
  String? pairingWith;

  /// Última falha ao abrir ou parear, com o nome do computador.
  ({LinkFailure failure, String name})? problem;

  List<Computer> get computers => _repository.computers;
  List<NearbyComputer> get pairable => _repository.pairable;
  PairingCode? get pairingCode => _repository.pairingCode;
  Shared? get shared => _repository.shared;
  LinkFailure? get shareFailure => _repository.shareFailure;

  /// Um computador quer ver esta tela.
  ScreenAsk? get screenAsk => _screen.ask;

  String computerName(String id) => _repository.computer(id)?.name ?? '';

  /// O controle deste celular está ligado na Acessibilidade.
  Future<bool> controlActive() => _screen.controlActive();

  Future<void> answerScreen({required bool accept, required String name}) async {
    try {
      await _screen.answer(accept: accept, name: name);
    } on LinkFailure catch (e) {
      problem = (failure: e, name: name);
      notifyListeners();
    }
  }

  /// Pedido já avisado fora do app.
  String? _noticed;

  void _noticeAsk() {
    final ask = _screen.ask;
    if (ask?.id == _noticed) return;
    _noticed = ask?.id;
    unawaited(ask == null ? _screen.hideNotice() : _screen.noticeAsk(computerName(ask.peer)));
  }

  /// O app veio para a tela.
  Future<void> resume() async {
    _screen.start();
    unawaited(_screen.hideNotice());
    try {
      await _repository.start();
    } on LinkFailure catch (e) {
      problem = (failure: e, name: '');
    }
    opening = false;
    notifyListeners();
  }

  /// O app saiu da tela.
  Future<void> pause() => _repository.stop();

  /// Pareia por código; devolve o computador, ou nulo se não deu certo.
  Future<Computer?> pairWithCode(String address, String name) =>
      _pair(name, () => _repository.pairWithCode(address.trim()));

  Future<void> answerPairing({required bool same}) => _repository.answerPairing(same: same);

  /// Nome no convite recebido por link; nulo se o link não é um convite.
  Future<String?> readInvite(String url) async {
    try {
      return await _repository.readInvite(url);
    } on LinkFailure catch (e) {
      problem = (failure: e, name: '');
      notifyListeners();
      return null;
    }
  }

  Future<Computer?> pairWithInvite(String url, String name) => _pair(name, () => _repository.pairWithInvite(url));

  Future<Computer?> _pair(String name, Future<Computer> Function() work) async {
    if (pairingWith != null) return null;
    pairingWith = name;
    problem = null;
    notifyListeners();
    try {
      return await work();
    } on LinkFailure catch (e) {
      problem = (failure: e, name: name);
      return null;
    } finally {
      pairingWith = null;
      notifyListeners();
    }
  }

  Future<void> setMine(String id, {required bool mine}) => _repository.setMine(id, mine: mine);

  Future<void> sendShared(String id) => _repository.sendShared(id);

  Future<void> dropShared() => _repository.dropShared();

  @override
  void notifyListeners() {
    if (!_disposed) super.notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    for (final s in _subscriptions) {
      unawaited(s.cancel());
    }
    super.dispose();
  }
}
