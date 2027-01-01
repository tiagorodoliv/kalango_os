import 'dart:ui';

import 'package:flutter_test/flutter_test.dart';
import 'package:kalango_link/data/repositories/screen_repository.dart';
import 'package:kalango_link/features/remote_screen/viewmodel/remote_gestures.dart';
import 'package:mocktail/mocktail.dart';

class _MockScreen extends Mock implements ScreenRepository {}

void main() {
  late _MockScreen screen;
  late RemoteGestures gestures;
  late List<String> sent;
  late Duration now;
  String at(Offset o) => '${o.dx.toStringAsFixed(2)},${o.dy.toStringAsFixed(2)}';

  void down(int finger, double x, double y) => gestures.down(finger, Offset(x, y), now);
  // Um segundo entre os movimentos: devagar, sem aceleração.
  void move(int finger, double x, double y, {int ms = 1000}) =>
      gestures.move(finger, Offset(x, y), now += Duration(milliseconds: ms));

  setUpAll(() {
    registerFallbackValue(Offset.zero);
    registerFallbackValue(TouchPhase.down);
  });

  setUp(() {
    screen = _MockScreen();
    sent = [];
    now = Duration.zero;
    when(() => screen.control).thenReturn(true);
    when(() => screen.touch(any(), any())).thenAnswer(
      (i) => sent.add('${(i.positionalArguments[0] as TouchPhase).name} ${at(i.positionalArguments[1] as Offset)}'),
    );
    when(() => screen.secondary(any())).thenAnswer((i) => sent.add('right ${at(i.positionalArguments[0] as Offset)}'));
    when(() => screen.scroll(any(), any())).thenAnswer((i) => sent.add('scroll ${at(i.positionalArguments[1] as Offset)}'));
    gestures = RemoteGestures(screen, onHold: () {})..resize(const Size(200, 100), 2);
  });

  testWidgets('passar o dedo move o cursor, e o toque clica nele', (tester) async {
    down(1, 20, 20);
    move(1, 30, 20);
    move(1, 50, 30);
    gestures.up(1);
    expect(sent, ['move 0.60,0.60']);
    sent.clear();
    // Em outro lugar da tela: o cursor não vai para baixo do dedo.
    await tester.pump(const Duration(seconds: 1));
    down(2, 5, 90);
    gestures.up(2);
    await tester.pump(const Duration(seconds: 1));
    expect(sent, ['down 0.60,0.60', 'up 0.60,0.60']);
  });

  test('depressa o cursor anda mais que o dedo, e para na borda', () {
    down(1, 20, 20);
    move(1, 30, 20);
    move(1, 50, 20, ms: 10);
    expect(sent, ['move 0.80,0.50']);
    move(1, 150, 20, ms: 10);
    expect(sent.last, 'move 1.00,0.50');
  });

  testWidgets('dois toques são um clique duplo', (tester) async {
    down(1, 20, 20);
    gestures.up(1);
    await tester.pump(const Duration(milliseconds: 100));
    down(2, 21, 20);
    gestures.up(2);
    await tester.pump(const Duration(seconds: 1));
    expect(sent, ['down 0.50,0.50', 'up 0.50,0.50', 'down 0.50,0.50', 'up 0.50,0.50']);
  });

  testWidgets('tocar e arrastar usa um aperto só', (tester) async {
    down(1, 20, 20);
    gestures.up(1);
    await tester.pump(const Duration(milliseconds: 100));
    down(2, 20, 20);
    move(2, 30, 20);
    await tester.pump(const Duration(seconds: 1));
    move(2, 50, 20);
    gestures.up(2);
    expect(sent, ['down 0.50,0.50', 'move 0.60,0.50', 'up 0.60,0.50']);
  });

  testWidgets('segurar e mover arrasta', (tester) async {
    down(1, 20, 20);
    await tester.pump(const Duration(seconds: 1));
    move(1, 30, 20);
    move(1, 50, 20);
    gestures.up(1);
    expect(sent, ['down 0.50,0.50', 'move 0.60,0.50', 'up 0.60,0.50']);
  });

  testWidgets('segurar e soltar é o botão direito', (tester) async {
    down(1, 20, 20);
    await tester.pump(const Duration(seconds: 1));
    gestures.up(1);
    expect(sent, ['right 0.50,0.50']);
  });

  test('tocar com dois dedos é o botão direito, uma vez só', () {
    down(1, 80, 20);
    down(2, 120, 20);
    gestures
      ..up(1)
      ..up(2);
    expect(sent, ['right 0.50,0.50']);
  });

  test('dois dedos rolam sem clicar', () {
    down(1, 80, 20);
    down(2, 120, 20);
    move(1, 80, 45);
    move(2, 120, 45);
    move(1, 80, 65);
    gestures
      ..up(1)
      ..up(2);
    // Dedos para baixo: o conteúdo desce, a página rola para cima.
    expect(sent, isNotEmpty);
    expect(sent.every((s) => s.startsWith('scroll 0.00,-')), isTrue, reason: '$sent');
  });

  test('a pinça aproxima sem clicar, e a imagem acompanha o cursor', () {
    down(1, 90, 50);
    down(2, 110, 50);
    move(1, 60, 50);
    move(2, 140, 50);
    move(1, 30, 50);
    gestures
      ..up(1)
      ..up(2);
    expect(sent, isEmpty);
    expect(gestures.zoom, greaterThan(1));
    final before = gestures.pan;
    down(3, 10, 50);
    move(3, 20, 50);
    for (var x = 40.0; x <= 200; x += 20) {
      move(3, x, 50);
    }
    expect(gestures.pan.dx, lessThan(before.dx));
    expect(gestures.cursor.dx, inInclusiveRange(0, 200));
  });

  test('cancelar no meio do arraste solta o botão', () {
    down(1, 20, 20);
    gestures.up(1);
    down(2, 20, 20);
    move(2, 40, 20);
    gestures.cancel();
    expect(sent.last, startsWith('up'));
  });

  test('só vendo, o dedo move a imagem ampliada', () {
    when(() => screen.control).thenReturn(false);
    down(1, 90, 50);
    down(2, 110, 50);
    move(1, 60, 50);
    move(2, 160, 50);
    gestures
      ..up(1)
      ..up(2);
    final before = gestures.pan;
    down(3, 100, 50);
    move(3, 90, 50);
    move(3, 80, 50);
    expect(gestures.pan.dx, closeTo(before.dx - 10, 0.01));
    expect(sent.where((s) => s.startsWith('move')), isEmpty);
  });
}
