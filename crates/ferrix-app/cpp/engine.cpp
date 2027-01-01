#include "desktop.h"
#include "engine.h"
#include "pictures.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QLocale>
#include <QtCore/QPointer>
#include <QtCore/QTranslator>

namespace ferrix {

static QPointer<QQmlApplicationEngine> current;

void prepareEngine(QQmlApplicationEngine &engine)
{
    current = &engine;
    qmlRegisterType<Video>("chat.ferrix.video", 1, 0, "Video");
    qmlRegisterType<Desktop>("chat.ferrix.video", 1, 0, "Desktop");
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, QCoreApplication::instance(),
                     [] { QCoreApplication::exit(1); }, Qt::QueuedConnection);
}

void useLanguage(const QString &language)
{
    static QTranslator *translator = nullptr;
    const QLocale system = QLocale::system();
    const QString code = language == QLatin1String("system") ? system.name().section(QLatin1Char('_'), 0, 0) : language;
    if (translator) {
        QCoreApplication::removeTranslator(translator);
        delete translator;
        translator = nullptr;
    }
    auto *loaded = new QTranslator(QCoreApplication::instance());
    if (code != QLatin1String("en") && loaded->load(QStringLiteral(":/ferrix/i18n/%1.qm").arg(code))) {
        QCoreApplication::installTranslator(loaded);
        translator = loaded;
    } else {
        delete loaded;
    }
    if (current)
        current->retranslate();
}

} // namespace ferrix
