# rustls-platform-verifier's Kotlin classes are reached only through JNI, and Flutter enables R8
# for release builds.
-keep, includedescriptorclasses class org.rustls.platformverifier.** { *; }
-keep class io.github.asm2025.axon.AxonTlsInit { *; }
