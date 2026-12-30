import 'dart:ui';

import 'link_failure.dart';

/// Textos do app: inglês por padrão, português quando o celular está em
/// português (o mesmo critério do KalangOS).
String tr(String en, String pt) => PlatformDispatcher.instance.locale.languageCode == 'pt' ? pt : en;

/// O que houve e o que fazer, para cada falha.
String failureText(LinkFailure failure, String name) => switch (failure.code) {
      'not-pairing' => tr(
          'Open Settings > Devices on the computer, then try again.',
          'Abra a página de conectar no computador e tente de novo.',
        ),
      'declined' => tr('$name declined.', '$name recusou.'),
      'timeout' => tr('$name did not answer.', '$name não respondeu.'),
      'not-paired' => tr(
          '$name no longer recognizes this device. Connect them again.',
          '$name não reconhece mais este aparelho. Conecte os dois de novo.',
        ),
      'network' || 'closed' => tr(
          "Can't reach $name. Check that both are on the same Wi-Fi.",
          'Não consigo alcançar $name. Confira se os dois estão na mesma rede.',
        ),
      'no-space' => tr('Not enough space on $name.', 'Não há espaço em $name.'),
      'locked' => tr(
          'The computer is locked. Unlock it and send again.',
          'O computador está bloqueado. Desbloqueie e envie de novo.',
        ),
      'version' => tr(
          'Update KalangOS Link and KalangOS to connect.',
          'Atualize o KalangOS Link e o KalangOS para conectar.',
        ),
      'cancelled' => tr('Cancelled', 'Cancelado'),
      'invite' => tr('This is not a KalangOS code.', 'Este não é um código do KalangOS.'),
      'busy' => tr('$name is busy. Try again.', '$name está ocupado. Tente de novo.'),
      'too-much' => tr('Too many files at once.', 'Arquivos demais de uma vez.'),
      'files' => tr("Couldn't read the files.", 'Não consegui ler os arquivos.'),
      _ => tr('Something went wrong. Try again.', 'Algo deu errado. Tente de novo.'),
    };
