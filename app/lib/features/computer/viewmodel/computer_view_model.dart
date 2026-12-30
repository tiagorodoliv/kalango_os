import 'dart:async';

import 'package:flutter/foundation.dart';

import '../../../core/link_failure.dart';
import '../../../data/models/computer.dart';
import '../../../data/models/timeline_item.dart';
import '../../../data/repositories/link_repository.dart';

/// Conversa e envios com um computador.
class ComputerViewModel extends ChangeNotifier {
  ComputerViewModel(this._repository, this.id) {
    _subscription = _repository.changes.listen((_) => notifyListeners());
  }

  final LinkRepository _repository;
  final String id;
  late final StreamSubscription<void> _subscription;

  /// Falha ao ler os arquivos escolhidos.
  LinkFailure? problem;

  /// Nulo depois de esquecido (por este lado ou pelo outro).
  Computer? get computer => _repository.computer(id);
  bool get connected => computer?.connected ?? false;
  List<TimelineItem> get timeline => _repository.timeline(id);

  Future<void> sendText(String text) async {
    final body = text.trim();
    if (body.isNotEmpty) await _repository.sendText(id, body);
  }

  Future<void> pickAndSend() async {
    problem = null;
    try {
      await _repository.pickAndSend(id);
    } on LinkFailure catch (e) {
      problem = e;
      notifyListeners();
    }
  }

  Future<void> cancel(TimelineItem item) => _repository.cancel(item);
  Future<void> answerOffer(TimelineItem item, {required bool accept}) =>
      _repository.answerOffer(item, accept: accept);
  Future<bool> open(String uri) => _repository.open(uri);
  Future<void> setMine({required bool mine}) => _repository.setMine(id, mine: mine);
  Future<void> forget() => _repository.forget(id);

  @override
  void dispose() {
    unawaited(_subscription.cancel());
    super.dispose();
  }
}
