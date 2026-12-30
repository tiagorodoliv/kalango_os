import 'dart:async';

import 'package:flutter/foundation.dart';

import '../../../core/link_failure.dart';
import '../../../data/models/computer.dart';
import '../../../data/models/nearby_computer.dart';
import '../../../data/repositories/link_repository.dart';

/// Início: computadores pareados, os que aceitam parear e o conteúdo vindo da
/// folha de compartilhar.
class HomeViewModel extends ChangeNotifier {
  HomeViewModel(this._repository) {
    _subscription = _repository.changes.listen((_) => notifyListeners());
  }

  final LinkRepository _repository;
  late final StreamSubscription<void> _subscription;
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

  /// O app veio para a tela.
  Future<void> resume() async {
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
    unawaited(_subscription.cancel());
    super.dispose();
  }
}
