plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "io.quicklan.android"
    compileSdk = 35

    defaultConfig {
        applicationId = "io.quicklan.android"
        minSdk = 26
        targetSdk = 35
        versionCode = 30
        versionName = "0.3.0"
        ndk {
            abiFilters += listOf("arm64-v8a", "x86_64")
        }
    }

    buildTypes {
        getByName("debug") {
            isDebuggable = true
        }
        getByName("release") {
            isMinifyEnabled = false
            isShrinkResources = false
            isDebuggable = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        buildConfig = true
    }

    packaging {
        jniLibs {
            useLegacyPackaging = false
        }
    }
}

dependencies {
    // The JNI verifier requires its matching Kotlin component.
    val lock = rootProject.file("native/Cargo.lock").readText().replace("\r\n", "\n")
    val verifier = Regex("""(?m)^name = "rustls-platform-verifier-android"\nversion = "([^"]+)"$""")
        .find(lock)?.groupValues?.get(1) ?: error("Android TLS verifier missing from Cargo.lock")
    implementation("org.rustls:rustls-platform-verifier:$verifier")
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-ktx:1.9.3")
    implementation("androidx.webkit:webkit:1.12.1")
    implementation("androidx.annotation:annotation:1.9.1")
}
