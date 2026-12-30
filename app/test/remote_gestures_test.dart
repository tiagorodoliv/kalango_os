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
  String at(Offset o) => '${o.dx.toStringAsFixed(2)},${o.dy.toStringAsFixed(2)}';

  setUpAll(() {
    registerFallbackValue(Offset.zero);
    registerFallbackValue(TouchPhase.down);
  });

  setUp(() {
    screen = _MockScreen();
    sent = [];
    when(() => screen.touch(any(), any())).thenAnswer(
      (i) => sent.add('${(i.positionalArguments[0] as TouchPhase).name} ${at(i.positionalArguments[1] as Offset)}'),
    );
    when(() => screen.secondary(any())).thenAnswer((i) => sent.add('right ${at(i.positionalArguments[0] as Offset)}'));
    when(() => screen.scroll(any(), any())).thenAnswer((i) => sent.add('scroll ${at(i.positionalArguments[1] as Offset)}'));
    gestures = RemoteGestures(screen, onView: () {}, onHold: () {})..resize(const Size(200, 100));
  });

  test('toque clica onde encostou', () {
    gestures
      ..down(1, const Offset(100, 50))
      ..move(1, const Offset(103, 50))
      ..up(1, const Offset(103, 50));
    expect(sent, ['down 0.50,0.50', 'up 0.50,0.50']);
  });

  test('arrastar aperta no começo e solta no fim', () {
    gestures
      ..down(1, const Offset(20, 50))
      ..move(1, const Offset(60, 50))
      ..up(1, const Offset(80, 50));
    expect(sent, ['down 0.10,0.50', 'move 0.30,0.50', 'up 0.40,0.50']);
  });

  testWidgets('segurar é o botão direito, uma vez só', (tester) async {
    gestures.down(1, const Offset(100, 50));
    await tester.pump(const Duration(seconds: 1));
    gestures.up(1, const Offset(100, 50));
    expect(sent, ['right 0.50,0.50']);
  });

  test('dois dedos rolam sem clicar', () {
    gestures
      ..down(1, const Offset(80, 20))
      ..down(2, const Offset(120, 20))
      ..move(1, const Offset(80, 45))
      ..move(2, const Offset(120, 45))
      ..move(1, const Offset(80, 65))
      ..up(1, const Offset(80, 65))
      ..up(2, const Offset(120, 45));
    // Dedos para baixo: o conteúdo desce, a página rola para cima.
    expect(sent, isNotEmpty);
    expect(sent.every((s) => s.startsWith('scroll 0.00,-')), isTrue, reason: '$sent');
  });

  test('a pinça aproxima, o ponto do meio fica no lugar e o clique acerta', () {
    gestures
      ..down(1, const Offset(90, 50))
      ..down(2, const Offset(110, 50))
      ..move(1, const Offset(70, 50))
      ..move(2, const Offset(130, 50))
      ..move(1, const Offset(60, 50))
      ..up(1, const Offset(60, 50))
      ..up(2, const Offset(130, 50));
    expect(sent, isEmpty);
    expect(gestures.zoom, greaterThan(1));
    // Os cantos da imagem continuam fora ou na borda da área.
    expect(gestures.pan.dx, inInclusiveRange(200 * (1 - gestures.zoom), 0));
    final corner = gestures.pan;
    gestures
      ..down(3, Offset(corner.dx + 50 * gestures.zoom, corner.dy + 50 * gestures.zoom))
      ..up(3, Offset(corner.dx + 50 * gestures.zoom, corner.dy + 50 * gestures.zoom));
    expect(sent, ['down 0.25,0.50', 'up 0.25,0.50']);
  });
}
