/// Um computador anunciado na rede.
class NearbyComputer {
  const NearbyComputer({required this.name, required this.id, required this.address});

  /// Nome anunciado: o do computador, se ele aceita parear, ou o próprio [id].
  final String name;
  final String? id;

  /// `ip:porta`.
  final String address;

  /// Está com a página de conectar aberta.
  bool get acceptsPairing => name != id;
}
