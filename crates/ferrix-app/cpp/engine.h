#pragma once

#include <QtCore/QString>
#include <QtQml/QQmlApplicationEngine>

namespace ferrix {

/// Remembers the engine for [useLanguage], and ends the program if it cannot
/// load the interface.
void prepareEngine(QQmlApplicationEngine &engine);

/// Shows all texts in `language`: `de`, `en` or `system`. What is not
/// translated stays English.
void useLanguage(const QString &language);

} // namespace ferrix
