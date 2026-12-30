plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "dev.phonebridge"
    compileSdk = 35
    // Con una clave propia y fija, cada versión se instala encima de la anterior.
    signingConfigs {
        getByName("debug") {
            System.getenv("PHONEBRIDGE_KEYSTORE")?.takeIf { it.isNotEmpty() }?.let {
                storeFile = file(it)
                storePassword = System.getenv("PHONEBRIDGE_KEYSTORE_PASSWORD")
                keyAlias = "phonebridge"
                keyPassword = System.getenv("PHONEBRIDGE_KEYSTORE_PASSWORD")
            }
        }
    }

    defaultConfig {
        applicationId = "dev.phonebridge"
        minSdk = 29
        targetSdk = 35
        versionCode = 7
        versionName = "0.7.0"
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
}

dependencies {
    implementation("io.github.jaredmdobson:concentus:1.0.2")
    // Escáner de QR: cámara (CameraX) y decodificador (ZXing), sin servicios de Google.
    implementation("com.google.zxing:core:3.5.3")
    implementation("androidx.activity:activity:1.9.3")
    implementation("androidx.camera:camera-camera2:1.4.1")
    implementation("androidx.camera:camera-lifecycle:1.4.1")
    implementation("androidx.camera:camera-view:1.4.1")
}
