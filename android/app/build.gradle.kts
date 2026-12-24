plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.dustinmcafee.notsyncing"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.dustinmcafee.notsyncing"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }
}

// The Rust library is built by cargo-ndk before the app is packaged.
val buildNative by tasks.registering(Exec::class) {
    description = "Builds libnotsyncing.so for every Android ABI"
    workingDir = rootDir
    commandLine("./build-native.sh", "release")
    inputs.dir(rootDir.resolve("../crates"))
    inputs.file(rootDir.resolve("../Cargo.lock"))
    outputs.dir(projectDir.resolve("src/main/jniLibs"))
}

tasks.named("preBuild") {
    dependsOn(buildNative)
}
