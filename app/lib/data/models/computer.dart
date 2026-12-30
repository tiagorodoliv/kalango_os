/// Um computador pareado.
class Computer {
  const Computer({
    required this.id,
    required this.name,
    required this.mine,
    required this.connected,
    this.showsScreen = false,
    this.lastAddress,
  });

  factory Computer.fromJson(Map<String, dynamic> json) => Computer(
        id: json['id'] as String,
        name: json['name'] as String,
        mine: json['mine'] as bool,
        connected: json['connected'] as bool? ?? false,
        showsScreen: json['screen'] as bool? ?? false,
        lastAddress: json['address'] as String?,
      );

  final String id;
  final String name;

  /// É da própria pessoa: os arquivos dele entram sem perguntar.
  final bool mine;
  final bool connected;

  /// Sabe mostrar a tela dele.
  final bool showsScreen;

  /// Último IP conhecido, sem a porta.
  final String? lastAddress;
}
