package org.kalangos.kalango_link

/** O núcleo em Rust (`link/ffi`), para o que o Dart não pode fazer: ele já acabou. */
object Core {
    init {
        System.loadLibrary("kalango_link_ffi")
    }

    /**
     * A tela do app foi destruída. O processo pode continuar (o
     * [ControlService] o segura): sem isto ele seguiria conectado, e os pedidos
     * do computador não chegariam a ninguém.
     */
    @JvmStatic
    external fun leave()
}
