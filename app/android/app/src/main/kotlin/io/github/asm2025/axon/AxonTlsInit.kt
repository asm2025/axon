package io.github.asm2025.axon

import android.content.Context

object AxonTlsInit {
    init {
        System.loadLibrary("axon_app_bridge")
    }

    external fun nativeInit(context: Context)

    fun init(context: Context) {
        nativeInit(context)
    }
}
