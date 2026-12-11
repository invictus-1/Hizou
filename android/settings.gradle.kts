rootProject.name = "Hizou"
include(":app")

// The half of Tauri that's written in Kotlin, from the same copy of it that Cargo builds.
val tauri = file("tauri.path").readText().trim()
include(":tauri")
project(":tauri").projectDir = file(tauri)
