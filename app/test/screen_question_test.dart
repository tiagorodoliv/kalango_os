import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:kalango_link/data/datasources/ffi_link_data_source.dart';
import 'package:kalango_link/data/datasources/screen_data_source.dart';
import 'package:kalango_link/data/repositories/link_repository.dart';
import 'package:kalango_link/data/repositories/screen_repository.dart';
import 'package:kalango_link/features/home/view/home_screen.dart';
import 'package:kalango_link/features/home/viewmodel/home_view_model.dart';
import 'package:material_ui/material_ui.dart';
import 'package:mocktail/mocktail.dart';

class _MockLink extends Mock implements FfiLinkDataSource {}

class _MockScreen extends Mock implements ScreenDataSource {}

class _MockRepository extends Mock implements LinkRepository {}

void main() {
  testWidgets('pedidos feitos com o app fora da tela: só o último pergunta, e responde', (tester) async {
    final (link, screen, computers) = (_MockLink(), _MockScreen(), _MockRepository());
    final events = StreamController<Map<String, dynamic>>();
    when(() => link.events).thenAnswer((_) => events.stream);
    when(() => link.call(any(), any())).thenAnswer((_) async => null);
    when(screen.controlActive).thenAnswer((_) async => true);
    when(screen.askClosed).thenAnswer((_) async {});
    when(() => screen.asked(any())).thenAnswer((_) async {});
    when(() => computers.changes).thenAnswer((_) => const Stream.empty());
    when(() => computers.computers).thenReturn(const []);
    when(() => computers.pairable).thenReturn(const []);
    when(computers.start).thenAnswer((_) async {});
    final repository = ScreenRepository(link, screen);
    GetIt.I
      ..registerSingleton<ScreenRepository>(repository)
      ..registerSingleton<LinkRepository>(computers)
      ..registerFactory(() => HomeViewModel(computers, repository));
    await tester.pumpWidget(const MaterialApp(home: HomeScreen()));

    // Sem desenhar entre um e outro, como fora da tela.
    for (final id in ['p1', 'p2']) {
      events.add({'e': 'screen-ask', 'id': id, 'peer': 'aa', 'control': true});
      await tester.idle();
      if (id == 'p1') events.add({'e': 'screen-ended', 'id': id, 'peer': 'aa'});
      await tester.idle();
    }
    verify(() => screen.asked('')).called(2);
    await tester.pumpAndSettle();

    expect(find.byType(AlertDialog), findsOneWidget);
    await tester.tap(find.byType(TextButton).last);
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsNothing);
    verify(() => link.call('screen-answer', {'id': 'p2', 'fd': null, 'control': true})).called(1);
  });
}
