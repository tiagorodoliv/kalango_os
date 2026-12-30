import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app/app.dart';
import 'app/injection.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  // As licenças das fontes pedem para acompanhar o app.
  LicenseRegistry.addLicense(() async* {
    const fonts = {'Inter': 'Inter-LICENSE', 'JetBrains Mono': 'JetBrainsMono-OFL'};
    for (final MapEntry(key: font, value: file) in fonts.entries) {
      yield LicenseEntryWithLineBreaks([font], await rootBundle.loadString('assets/fonts/$file.txt'));
    }
  });
  setUpInjection();
  runApp(const LinkApp());
}
