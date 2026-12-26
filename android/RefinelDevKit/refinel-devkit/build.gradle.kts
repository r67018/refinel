import java.io.File

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
}

android {
    namespace = "dev.refinel.devkit"
    compileSdk = 35

    defaultConfig {
        minSdk = 26
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        compose = true
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
        unitTests.isIncludeAndroidResources = true
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2025.01.00")
    api(composeBom)

    api("androidx.compose.foundation:foundation")
    api("androidx.compose.ui:ui")
    api("androidx.compose.ui:ui-graphics")
    api("androidx.compose.ui:ui-text")
    api("androidx.compose.material3:material3")
    api("androidx.compose.material:material-icons-extended")
    api("androidx.compose.runtime:runtime")

    api("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.10.1")
    api("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.1")
    api("org.jetbrains.kotlinx:kotlinx-serialization-json:1.8.0")
    api("com.squareup.okhttp3:okhttp:4.12.0")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.10.1")
    testImplementation(composeBom)
    testImplementation("org.robolectric:robolectric:4.14.1")
    testImplementation("androidx.compose.ui:ui-test-junit4")
    testImplementation("androidx.test:core:1.6.1")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}

tasks.register("writeComposeTypecheckConfig") {
    dependsOn(
        "processDebugUnitTestResources",
        "packageDebugUnitTestForUnitTest",
        "generateDebugUnitTestConfig",
        tasks.named<org.gradle.api.tasks.testing.Test>("testDebugUnitTest").map { it.classpath },
    )
    doLast {
        val outPath = providers.gradleProperty("refinelTypecheckConfigOut").orNull
            ?: error("missing -PrefinelTypecheckConfigOut=<path>")
        val kotlinVersion = kotlin.coreLibrariesVersion
        val boot = android.bootClasspath.joinToString(File.pathSeparator) { it.absolutePath }
        val classpath = configurations.getByName("debugCompileClasspath")
            .incoming
            .artifactView {
                attributes {
                    attribute(
                        org.gradle.api.artifacts.type.ArtifactTypeDefinition.ARTIFACT_TYPE_ATTRIBUTE,
                        "android-classes-jar",
                    )
                }
            }
            .files
            .files
            .joinToString(File.pathSeparator) { it.absolutePath }
        val compiler = configurations.detachedConfiguration(
            dependencies.create("org.jetbrains.kotlin:kotlin-compiler-embeddable:$kotlinVersion"),
        ).resolve().joinToString(File.pathSeparator) { it.absolutePath }
        val plugin = configurations.detachedConfiguration(
            dependencies.create("org.jetbrains.kotlin:kotlin-compose-compiler-plugin-embeddable:$kotlinVersion"),
        ).resolve().joinToString(File.pathSeparator) { it.absolutePath }
        val testClasspath = tasks.named<org.gradle.api.tasks.testing.Test>("testDebugUnitTest")
            .get()
            .classpath
            .files
            .filter { it.exists() }
            .joinToString(File.pathSeparator) { it.absolutePath }
        val testCompileClasspath = configurations.getByName("debugUnitTestCompileClasspath")
            .incoming
            .artifactView {
                attributes {
                    attribute(
                        org.gradle.api.artifacts.type.ArtifactTypeDefinition.ARTIFACT_TYPE_ATTRIBUTE,
                        "android-classes-jar",
                    )
                }
            }
            .files
            .files
            .joinToString(File.pathSeparator) { it.absolutePath }
        val roboDepsDir = layout.buildDirectory.dir("robolectric-deps").get().asFile
        roboDepsDir.mkdirs()
        val androidAllCoords = listOf(
            "org.robolectric:android-all-instrumented:14-robolectric-10818077-i7",
            "org.robolectric:android-all-instrumented:15-robolectric-12650502-i7",
        )
        for (coord in androidAllCoords) {
            // Resolve each coordinate in its own configuration so Gradle's conflict
            // resolution cannot drop the older SDK jar.
            val resolved = configurations.detachedConfiguration(
                dependencies.create(coord),
            ).resolve()
            for (jarFile in resolved) {
                val dest = File(roboDepsDir, jarFile.name)
                if (!dest.isFile || dest.length() != jarFile.length()) {
                    jarFile.copyTo(dest, overwrite = true)
                }
            }
        }
        val outFile = file(outPath)
        outFile.parentFile?.mkdirs()
        outFile.writeText(
            buildString {
                appendLine("BOOT=$boot")
                appendLine("CLASSPATH=$classpath")
                appendLine("COMPILER=$compiler")
                appendLine("PLUGIN=$plugin")
                appendLine("TEST_CLASSPATH=$testClasspath")
                appendLine("TEST_COMPILE_CLASSPATH=$testCompileClasspath")
                appendLine("ROBOLECTRIC_DEP_DIR=${roboDepsDir.absolutePath}")
            },
        )
    }
}
