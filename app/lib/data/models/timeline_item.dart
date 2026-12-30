import '../../core/link_failure.dart';

/// Situação de uma mensagem ou envio.
enum ItemStatus { waiting, active, done, failed }

/// Uma linha da conversa com um computador: texto ou arquivos.
class TimelineItem {
  TimelineItem.text({required this.id, required this.outgoing, required String this.text, required this.status})
      : files = const [],
        total = 0;

  TimelineItem.files({
    required this.id,
    required this.outgoing,
    required this.files,
    required this.total,
    required this.status,
  }) : text = null;

  final String id;

  /// Saiu deste celular.
  final bool outgoing;
  final String? text;

  /// Nomes dos arquivos.
  final List<String> files;

  /// Tamanho somado, em bytes (0 = ainda não se sabe).
  int total;
  int done = 0;
  ItemStatus status;
  LinkFailure? failure;

  /// Espera a pessoa aceitar.
  bool asking = false;

  /// Algum arquivo é um programa.
  bool runsCode = false;

  /// Onde abrir os arquivos recebidos.
  List<String> uris = const [];
}
