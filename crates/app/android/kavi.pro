# R8 cannot detect classes called from Rust through JNI and removes them from
# minified release builds. Keep them explicitly.
-keep class app.kavi.reader.ScreenControl { *; }
-keep class app.kavi.reader.VisualState { *; }
-keep class app.kavi.reader.VisualState$* { *; }
-keep class app.kavi.reader.UiRotation { *; }
-keep class app.kavi.reader.FontCatalog { *; }
-keep class app.kavi.reader.auth.** { *; }
-keep class app.kavi.reader.update.UpdateBridge { *; }
