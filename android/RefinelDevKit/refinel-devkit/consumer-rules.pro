# Keep kotlinx.serialization serializers for Refinel v7 wire protocol.
-keepattributes *Annotation*, InnerClasses
-dontnote kotlinx.serialization.AnnotationsKt
-keepclassmembers class dev.refinel.devkit.protocol.** {
    *** Companion;
}
-keepclasseswithmembers class dev.refinel.devkit.protocol.** {
    kotlinx.serialization.KSerializer serializer(...);
}
