import 'package:material_ui/material_ui.dart';

import 'app/app.dart';
import 'app/injection.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  setUpInjection();
  runApp(const LinkApp());
}
