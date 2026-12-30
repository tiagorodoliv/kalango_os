import 'package:material_ui/material_ui.dart';

import '../../../app/theme.dart';
import '../../../core/strings.dart';
import '../../../data/repositories/link_repository.dart';

/// O número para comparar com o do computador.
class PairingCodeView extends StatelessWidget {
  const PairingCodeView({required this.pairing, required this.onAnswer, super.key});

  final PairingCode pairing;
  final void Function({required bool same}) onAnswer;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final code = pairing.code;
    return Center(
      child: SingleChildScrollView(
        padding: const EdgeInsets.all(24),
        child: Column(
          children: [
            Text(pairing.name, style: theme.textTheme.titleMedium, textAlign: TextAlign.center),
            const SizedBox(height: 24),
            Semantics(
              // Dígito por dígito no leitor de tela.
              label: code.split('').join(' '),
              excludeSemantics: true,
              child: Text(
                '${code.substring(0, 3)} ${code.substring(3)}',
                style: theme.textTheme.displayMedium
                    ?.copyWith(color: theme.colorScheme.primary, fontFamily: monoFont),
              ),
            ),
            const SizedBox(height: 24),
            Text(
              tr('Is the number the same on both?', 'O número é o mesmo nos dois?'),
              style: theme.textTheme.titleLarge,
              textAlign: TextAlign.center,
            ),
            const SizedBox(height: 24),
            FilledButton(
              onPressed: () => onAnswer(same: true),
              child: Text(tr("Yes, it's the same", 'Sim, é o mesmo')),
            ),
            const SizedBox(height: 8),
            TextButton(onPressed: () => onAnswer(same: false), child: Text(tr('No', 'Não'))),
          ],
        ),
      ),
    );
  }
}
