//! Android TLS verifier initialization, called from Kotlin before any TLS request.

#[cfg(target_os = "android")]
mod android {
    use std::sync::OnceLock;

    use jni::EnvUnowned;
    use jni::errors::{Error as JniError, ThrowRuntimeExAndDefault};
    use jni::objects::JObject;

    static TLS_INIT: OnceLock<()> = OnceLock::new();

    /// The JNI entry point called by `AxonTlsInit.init(context)` in `AxonApplication.onCreate`.
    ///
    /// The package is fixed (`io.github.asm2025.axon`) across all flavors, so the symbol is stable
    /// while `applicationId` varies.
    #[expect(
        unsafe_code,
        reason = "the JNI entry point must be exported with #[unsafe(no_mangle)]"
    )]
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_asm2025_axon_AxonTlsInit_nativeInit<'local>(
        mut unowned_env: EnvUnowned<'local>,
        _instance: JObject<'local>,
        context: JObject<'local>,
    ) {
        unowned_env
            .with_env(|env| -> Result<(), JniError> {
                if TLS_INIT.get().is_some() {
                    return Ok(());
                }
                rustls_platform_verifier::android::init_with_env(env, context)?;
                let _ = TLS_INIT.set(());
                Ok(())
            })
            .resolve::<ThrowRuntimeExAndDefault>();
    }
}
