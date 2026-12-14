# Keep kotlinx.serialization serializers for Fixir v7 wire protocol.
-keepattributes *Annotation*, InnerClasses
-dontnote kotlinx.serialization.AnnotationsKt
-keepclassmembers class dev.fixir.devkit.protocol.** {
    *** Companion;
}
-keepclasseswithmembers class dev.fixir.devkit.protocol.** {
    kotlinx.serialization.KSerializer serializer(...);
}
