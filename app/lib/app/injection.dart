import 'package:get_it/get_it.dart';

import '../data/datasources/android_device_data_source.dart';
import '../data/datasources/ffi_link_data_source.dart';
import '../data/datasources/screen_data_source.dart';
import '../data/repositories/link_repository.dart';
import '../data/repositories/screen_repository.dart';
import '../features/home/viewmodel/home_view_model.dart';

/// Registra as dependências do app: datasources, repositório e ViewModels.
void setUpInjection() {
  final getIt = GetIt.instance;
  getIt.registerLazySingleton(FfiLinkDataSource.new);
  getIt.registerLazySingleton(AndroidDeviceDataSource.new);
  getIt.registerLazySingleton(
    () => LinkRepository(getIt<FfiLinkDataSource>(), getIt<AndroidDeviceDataSource>()),
  );
  getIt.registerLazySingleton(ScreenDataSource.new);
  getIt.registerLazySingleton(() => ScreenRepository(getIt<FfiLinkDataSource>(), getIt<ScreenDataSource>()));
  getIt.registerFactory(() => HomeViewModel(getIt<LinkRepository>(), getIt<ScreenRepository>()));
}
