import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:kalango_link/core/link_failure.dart';
import 'package:kalango_link/data/datasources/android_device_data_source.dart';
import 'package:kalango_link/data/datasources/ffi_link_data_source.dart';
import 'package:kalango_link/data/models/timeline_item.dart';
import 'package:kalango_link/data/repositories/link_repository.dart';
import 'package:mocktail/mocktail.dart';

class _MockLink extends Mock implements FfiLinkDataSource {}

class _MockDevice extends Mock implements AndroidDeviceDataSource {}

void main() {
  late _MockLink link;
  late _MockDevice device;
  late StreamController<Map<String, dynamic>> events;
  late StreamController<Map<dynamic, dynamic>> nearby;
  late LinkRepository repository;

  Map<String, dynamic> pc({bool connected = false}) =>
      {'id': 'aa', 'name': 'PC', 'mine': false, 'connected': connected, 'address': '192.168.1.2'};

  setUp(() async {
    link = _MockLink();
    device = _MockDevice();
    events = StreamController();
    nearby = StreamController.broadcast(); // ouvida de novo a cada volta
    when(() => link.events).thenAnswer((_) => events.stream);
    when(() => link.call(any(), any())).thenAnswer((_) async => null);
    when(() => link.call('peers')).thenAnswer((_) async => [pc()]);
    when(device.info).thenAnswer((_) async => {'name': 'Celular', 'data': '/d', 'incoming': '/i'});
    when(device.takeShared).thenAnswer((_) async => null);
    when(device.discover).thenAnswer((_) => nearby.stream);
    when(() => device.discard(any())).thenAnswer((_) async {});
    repository = LinkRepository(link, device);
    await repository.start();
  });

  tearDown(() => repository.stop());

  Future<void> emit(Map<String, dynamic> event) async {
    events.add(event);
    await pumpEventQueue();
  }

  group('LinkRepository', () {
    test('conecta pelo último endereço e, quando acha na rede, pelo anunciado', () async {
      verify(() => link.call('connect', {'peer': 'aa', 'address': '192.168.1.2:28740'})).called(1);
      nearby.add({'found': 'aa', 'id': 'aa', 'address': '192.168.1.9:28741'});
      await pumpEventQueue();
      verify(() => link.call('connect', {'peer': 'aa', 'address': '192.168.1.9:28741'})).called(1);
    });

    test('ao voltar para a tela, confere as conexões e refaz as que caíram', () async {
      when(() => link.call('peers')).thenAnswer((_) async => [pc(connected: true)]);
      await emit({'e': 'connected', 'peer': 'aa'});
      await repository.stop();
      clearInteractions(link);
      when(() => link.call('check')).thenAnswer((_) async {
        when(() => link.call('peers')).thenAnswer((_) async => [pc()]);
      });
      await repository.start();
      verifyInOrder([
        () => link.call('check'),
        () => link.call('peers'),
        () => link.call('connect', {'peer': 'aa', 'address': '192.168.1.2:28740'}),
      ]);
    });

    test('só oferece parear com quem aceita e ainda não é conhecido', () async {
      nearby
        ..add({'found': 'aa', 'id': 'aa', 'address': '1.1.1.1:1'})
        ..add({'found': 'bb', 'id': 'bb', 'address': '1.1.1.2:1'})
        ..add({'found': 'Sala', 'id': 'cc', 'address': '1.1.1.3:1'});
      await pumpEventQueue();
      expect(repository.pairable.map((n) => n.name), ['Sala']);
      nearby.add({'lost': 'Sala'});
      await pumpEventQueue();
      expect(repository.pairable, isEmpty);
    });

    test('mensagem repetida aparece uma vez', () async {
      final text = {'e': 'text', 'peer': 'aa', 'id': 'm1', 'body': 'oi', 'time': 1};
      await emit(text);
      await emit(text);
      expect(repository.timeline('aa').single.text, 'oi');
    });

    test('falha no envio fica na conversa e a cópia é apagada', () async {
      when(() => link.call('send', any())).thenAnswer((_) async => throw const LinkFailure('declined'));
      await repository.sendFiles('aa', ['/cache/x/foto.jpg']);
      final item = repository.timeline('aa').single;
      expect((item.files.single, item.status, item.failure?.code), ('foto.jpg', ItemStatus.failed, 'declined'));
      verify(() => device.discard(['/cache/x/foto.jpg'])).called(1);
    });

    test('envio que acha a conexão caída reconecta e tenta de novo', () async {
      var tries = 0;
      when(() => link.call('send', any()))
          .thenAnswer((_) async => ++tries == 1 ? throw const LinkFailure('network') : null);
      await repository.sendFiles('aa', ['/cache/x/foto.jpg']);
      expect((tries, repository.timeline('aa').single.status), (2, ItemStatus.done));
      verify(() => link.call('connect', any())).called(2); // ao abrir e agora
    });

    test('não repete um envio que já tinha começado', () async {
      var tries = 0;
      when(() => link.call('send', any())).thenAnswer((call) async {
        tries++;
        final id = (call.positionalArguments[1] as Map)['id'];
        await emit({'e': 'progress', 'peer': 'aa', 'id': id, 'done': 5, 'total': 10});
        throw const LinkFailure('closed');
      });
      await repository.sendFiles('aa', ['/cache/x/foto.jpg']);
      expect((tries, repository.timeline('aa').single.status), (1, ItemStatus.failed));
    });

    test('compartilhado que não pôde ser lido vira falha, não envio', () async {
      final shared = verify(() => device.onShared(captureAny())).captured.single as void Function();
      when(device.takeShared).thenAnswer((_) async => {'paths': <String>[], 'text': null, 'failed': true});
      shared();
      await pumpEventQueue();
      expect((repository.shared, repository.shareFailure?.code), (null, 'files'));
      when(device.takeShared).thenAnswer((_) async => {'paths': ['/c/a.jpg'], 'failed': false});
      shared();
      await pumpEventQueue();
      expect((repository.shared?.paths.single, repository.shareFailure), ('/c/a.jpg', null));
    });

    test('recebido vai para os Downloads, mesmo que só uma parte chegue', () async {
      when(() => device.publish('/i/o1/a.jpg')).thenAnswer((_) async => 'content://1');
      await emit({
        'e': 'offer', 'peer': 'aa', 'id': 'o1', 'total': 10, 'ask': true,
        'files': [
          {'name': 'a.jpg', 'size': 5, 'runsCode': false},
          {'name': 'b.apk', 'size': 5, 'runsCode': true},
        ],
      });
      final item = repository.timeline('aa').single;
      expect((item.asking, item.runsCode), (true, true));
      await emit({'e': 'received', 'peer': 'aa', 'id': 'o1', 'saved': ['/i/o1/a.jpg'], 'error': 'closed'});
      expect((item.asking, item.status), (false, ItemStatus.failed));
      expect(item.uris, ['content://1']);
    });
  });
}
