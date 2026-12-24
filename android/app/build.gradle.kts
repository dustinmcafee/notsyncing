plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// The version is written down once, in the workspace's Cargo.toml. The app
// takes its name from there and packs the three numbers into its code, two
// digits each, so that every release installs over the one before.
val appVersion: String = rootDir.resolve("../Cargo.toml").readLines()
    .firstNotNullOfOrNull { Regex("""^version = "(.+)"""").find(it)?.groupValues?.get(1) }
    ?: error("no version in Cargo.toml")
val appVersionCode: Int = appVersion.substringBefore('-').split('.').map { it.toInt() }
    .let { (major, minor, patch) -> major * 10_000 + minor * 100 + patch }
    .coerceAtLeast(1)

// For signing a release on your own machine: the keystore these point at is
// used when they are set, and without them the release build comes out
// unsigned. The release pipeline does not sign here at all. It builds
// unsigned and signs in a separate job, so that the key is never in the same
// process as the compiler and its plugins. An empty value counts as unset.
fun env(name: String): String? = System.getenv(name)?.takeIf { it.isNotBlank() }
val keystoreFile: String? = env("ANDROID_KEYSTORE_FILE")

android {
    namespace = "com.dustinmcafee.notsyncing"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.dustinmcafee.notsyncing"
        minSdk = 26
        targetSdk = 35
        versionCode = appVersionCode
        versionName = appVersion
    }

    signingConfigs {
        if (keystoreFile != null) {
            create("release") {
                storeFile = file(keystoreFile)
                storePassword = env("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = env("ANDROID_KEY_ALIAS")
                // The key's own password, or the keystore's if it has none.
                keyPassword = env("ANDROID_KEY_PASSWORD") ?: env("ANDROID_KEYSTORE_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("release")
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
    inputs.file(rootDir.resolve("../Cargo.toml"))
    outputs.dir(projectDir.resolve("src/main/jniLibs"))
}

tasks.named("preBuild") {
    dependsOn(buildNative)
}
