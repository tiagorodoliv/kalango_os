import 'dart:async';

import 'package:get_it/get_it.dart';
import 'package:material_ui/material_ui.dart';

import '../core/strings.dart';
import '../data/repositories/link_repository.dart';
import '../data/repositories/screen_repository.dart';

/// Enquanto um computador vê esta tela: quem é, como deixá-lo controlar e
/// "Parar". Vazio no resto do tempo.
class WatchedBanner extends StatelessWidget {
  const WatchedBanner({super.key});

  @override
  Widget build(BuildContext context) {
    final screen = GetIt.I<ScreenRepository>();
    return StreamBuilder(
      stream: screen.changes,
      builder: (context, _) {
        final watcher = screen.watcher;
        if (watcher == null) return const SizedBox.shrink();
        final name = GetIt.I<LinkRepository>().computer(watcher)?.name ?? '';
        return Card(
          margin: const EdgeInsets.fromLTRB(16, 8, 16, 8),
          child: Padding(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  screen.watcherControls
                      ? tr('$name is controlling this phone', '$name está controlando este celular')
                      : tr('$name is seeing this screen', '$name está vendo esta tela'),
                  style: Theme.of(context).textTheme.titleMedium,
                ),
                if (!screen.watcherControls) ...[
                  const SizedBox(height: 8),
                  Text(tr(
                    'To control it from the computer, open Accessibility and turn on KalangOS Link. '
                        'You only do this once.\n\nIf Android says the setting is restricted: phone Settings > '
                        'Apps > KalangOS Link > ⋮ > Allow restricted settings.',
                    'Para mexer nele pelo computador, abra a Acessibilidade e ligue o KalangOS Link. '
                        'Isso só é feito uma vez.\n\nSe o Android disser que a configuração é restrita: '
                        'Configurações do celular > Apps > KalangOS Link > ⋮ > Permitir configurações restritas.',
                  )),
                ],
                const SizedBox(height: 12),
                Wrap(
                  spacing: 12,
                  children: [
                    if (!screen.watcherControls)
                      FilledButton(
                        onPressed: () => unawaited(screen.openControlSettings()),
                        child: Text(tr('Open Accessibility', 'Abrir Acessibilidade')),
                      ),
                    OutlinedButton(
                      onPressed: () => unawaited(screen.stop()),
                      child: Text(tr('Stop', 'Parar')),
                    ),
                  ],
                ),
              ],
            ),
          ),
        );
      },
    );
  }
}
