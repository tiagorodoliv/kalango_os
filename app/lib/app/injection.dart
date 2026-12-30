import 'package:get_it/get_it.dart';

import '../data/datasources/android_device_data_source.dart';
import '../data/datasources/ffi_link_data_source.dart';
import '../data/repositories/link_repository.dart';
import '../features/home/viewmodel/home_view_model.dart';

/// Registra as dependências do app: datasources, repositório e ViewModels.
void setUpInjection() {
  final getIt = GetIt.instance;
  getIt.registerLazySingleton(FfiLinkDataSource.new);
  getIt.registerLazySingleton(AndroidDeviceDataSource.new);
  getIt.registerLazySingleton(
    () => LinkRepository(getIt<FfiLinkDataSource>(), getIt<AndroidDeviceDataSource>()),
  );
  getIt.registerFactory(() => HomeViewModel(getIt<LinkRepository>()));
}
