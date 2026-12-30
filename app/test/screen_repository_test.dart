import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:kalango_link/core/link_failure.dart';
import 'package:kalango_link/data/datasources/ffi_link_data_source.dart';
import 'package:kalango_link/data/datasources/screen_data_source.dart';
import 'package:kalango_link/data/repositories/link_repository.dart';
import 'package:kalango_link/data/repositories/screen_repository.dart';
import 'package:kalango_link/features/remote_screen/viewmodel/remote_screen_view_model.dart';
import 'package:mocktail/mocktail.dart';

class _MockLink extends Mock implements FfiLinkDataSource {}

class _MockScreen extends Mock implements ScreenDataSource {}

class _MockRepository extends Mock implements LinkRepository {}

void main() {
  late _MockLink link;
  late _MockScreen screen;
  late StreamController<Map<String, dynamic>> events;
  late void Function(String) state;
  late ScreenRepository repository;

  setUpAll(() => registerFallbackValue(({required bool on}) {}));

  setUp(() {
    link = _MockLink();
    screen = _MockScreen();
    events = StreamController();
    when(() => link.events).thenAnswer((_) => events.stream);
    when(() => link.call(any(), any())).thenAnswer((_) async => null);
    when(() => screen.input(any())).thenAnswer((_) async {});
    when(screen.leave).thenAnswer((_) async {});
    when(screen.controlActive).thenAnswer((_) async => true);
    when(screen.view).thenAnswer((_) async => (texture: 7, fd: 42));
    when(() => screen.listen(state: any(named: 'state'), control: any(named: 'control')))
        .thenAnswer((i) => state = i.namedArguments[#state] as void Function(String));
    repository = ScreenRepository(link, screen)..start();
  });

  test('ver: só manda toques quando o computador deixa, e guarda o motivo do fim', () async {
    final end = Completer<dynamic>();
    when(() => link.call('screen-view', any())).thenAnswer((_) => end.future);
    final done = repository.view('aa');
    await pumpEventQueue();
    verify(() => link.call('screen-view', {'peer': 'aa', 'id': 'screen-1', 'fd': 42, 'control': true})).called(1);
    repository.key('enter');
    verifyNever(() => screen.input(any()));
    state('{"c":"start","control":true}');
    state('{"c":"size","width":1920,"height":810}');
    repository.touch(TouchPhase.down, const Offset(0.5, 2));
    verify(() => screen.input('{"c":"input","i":"touch","phase":"down","x":0.5,"y":1.0}')).called(1);
    expect((repository.texture, repository.size?.width), (7, 1920));
    end.completeError(const LinkFailure('declined'));
    await done;
    expect((repository.texture, repository.failure?.code), (null, 'declined'));
  });

  test('mostrar: recusa sem abrir a captura; aceito, passa a ponta ao núcleo', () async {
    events.add({'e': 'screen-ask', 'id': 'p1', 'peer': 'aa', 'control': true});
    await pumpEventQueue();
    expect(repository.ask?.id, 'p1');
    expect(await repository.answer(accept: false), isFalse);
    verify(() => link.call('screen-answer', {'id': 'p1', 'fd': null, 'control': true})).called(1);
    verifyNever(() => screen.share(any()));

    events.add({'e': 'screen-ask', 'id': 'p2', 'peer': 'aa', 'control': true});
    await pumpEventQueue();
    when(() => screen.share('PC')).thenAnswer((_) async => 55);
    expect(await repository.answer(accept: true, name: 'PC'), isTrue);
    verify(() => link.call('screen-answer', {'id': 'p2', 'fd': 55, 'control': true})).called(1);
    expect((repository.watcher, repository.watcherControls), ('aa', true));
    events.add({'e': 'screen-ended', 'id': 'p2', 'peer': 'aa'});
    await pumpEventQueue();
    expect(repository.watcher, isNull);
  });

  test('o campo escondido vira letras e apagamentos', () async {
    when(() => link.call('screen-view', any())).thenAnswer((_) => Completer<dynamic>().future);
    final vm = RemoteScreenViewModel(repository, _MockRepository(), 'aa', onHold: () {});
    state('{"c":"start","control":true}');
    const blank = RemoteScreenViewModel.blank;
    expect(vm.edited('${blank}olá'), isFalse);
    expect(vm.edited('${blank}ole'), isFalse);
    expect(verify(() => screen.input(captureAny())).captured, [
      '{"c":"input","i":"text","text":"olá"}',
      '{"c":"input","i":"key","key":"backspace"}',
      '{"c":"input","i":"text","text":"e"}',
    ]);
    vm.dispose();
  });
}
