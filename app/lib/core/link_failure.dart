/// Falha de um pedido ao núcleo, com o código de `link/ffi`.
class LinkFailure implements Exception {
  const LinkFailure(this.code, [this.detail = '']);

  final String code;
  final String detail;

  @override
  String toString() => 'LinkFailure($code): $detail';
}
