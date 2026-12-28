import org.gradle.api.GradleException

plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

val expectedVerifierAndroid = "0.2.0"
val cargoLock = rootProject.file("../rust/Cargo.lock")
if (!cargoLock.isFile) {
    throw GradleException("app/rust/Cargo.lock is missing; cannot verify the rustls-platform-verifier version")
}
val cargoLockText = cargoLock.readText()
val verifierAndroidLocked = Regex(
    "(?m)^name = \"rustls-platform-verifier-android\"\\r?\\nversion = \"([^\"]+)\"$"
).find(cargoLockText)?.groupValues?.get(1)
if (verifierAndroidLocked != expectedVerifierAndroid) {
    throw GradleException(
        "app/rust/Cargo.lock pins rustls-platform-verifier-android=${verifierAndroidLocked ?: "missing"}, " +
            "but app/android/app/build.gradle.kts needs $expectedVerifierAndroid"
    )
}

repositories {
    maven {
        url = uri("https://github.com/rustls/rustls-platform-verifier/raw/maven-archive/android-release-support/maven/")
        content {
            includeGroup("org.rustls")
        }
    }
}

android {
    namespace = "io.github.asm2025.axon"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        resValues = true
    }

    defaultConfig {
        applicationId = "io.github.asm2025.axon"
        minSdk = 29
        targetSdk = flutter.targetSdkVersion
        versionCode = flutter.versionCode
        versionName = flutter.versionName
    }

    flavorDimensions += "env"
    productFlavors {
        create("development") {
            dimension = "env"
            applicationId = "io.github.asm2025.axon.dev"
            resValue("string", "app_name", "axon (dev)")
        }
        create("qa") {
            dimension = "env"
            applicationId = "io.github.asm2025.axon.qa"
            resValue("string", "app_name", "axon (qa)")
        }
        create("production") {
            dimension = "env"
            applicationId = "io.github.asm2025.axon"
            resValue("string", "app_name", "axon")
        }
    }

    buildTypes {
        release {
            signingConfig = signingConfigs.getByName("debug")
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }
}

dependencies {
    implementation("org.rustls:rustls-platform-verifier:0.2.0")
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}
