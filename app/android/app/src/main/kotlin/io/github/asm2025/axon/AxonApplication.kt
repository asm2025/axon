package io.github.asm2025.axon

import android.app.Application

class AxonApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        AxonTlsInit.init(applicationContext)
    }
}
