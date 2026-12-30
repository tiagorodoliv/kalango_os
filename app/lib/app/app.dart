import 'package:material_ui/material_ui.dart';

import '../features/home/view/home_screen.dart';
import 'theme.dart';

/// Raiz do app.
class LinkApp extends StatelessWidget {
  const LinkApp({super.key});

  @override
  Widget build(BuildContext context) => MaterialApp(
        title: 'KalangOS Link',
        debugShowCheckedModeBanner: false,
        theme: linkTheme(Brightness.light),
        darkTheme: linkTheme(Brightness.dark),
        home: const HomeScreen(),
      );
}
