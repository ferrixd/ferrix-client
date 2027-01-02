#pragma once

#include <QtCore/QHash>
#include <QtCore/QMutex>
#include <QtCore/QString>
#include <QtGui/QImage>
#include <QtQuick/QQuickItem>

#include "rust/cxx.h"

namespace ferrix {

/// Shows a picture wherever a [Video] has this name; an empty one takes it
/// away. Any thread may call this.
void showPicture(rust::Str name, uint32_t width, uint32_t height, rust::Slice<const uint8_t> rgbx);

/// The pixels of a picture, and its size; empty if there is none.
rust::Vec<uint8_t> copyPicture(rust::Str name, uint32_t &width, uint32_t &height);

/// Tells all videos that there is a new picture.
class Pictures : public QObject
{
    Q_OBJECT
public:
    QMutex mutex;
    QHash<QString, QImage> images;

Q_SIGNALS:
    void changed(const QString &name);
};

/// A moving picture of a call.
class Video : public QQuickItem
{
    Q_OBJECT
    /// Which picture this is.
    Q_PROPERTY(QString source READ source WRITE setSource NOTIFY sourceChanged)
    /// Whether there is one, and its size.
    Q_PROPERTY(QSize size READ size NOTIFY sizeChanged)
    /// Fills everything and cuts off the rest, instead of showing all.
    Q_PROPERTY(bool fill MEMBER m_fill NOTIFY fillChanged)
    /// Like in a mirror.
    Q_PROPERTY(bool mirrored MEMBER m_mirrored NOTIFY mirroredChanged)

public:
    explicit Video(QQuickItem *parent = nullptr);

    QString source() const { return m_source; }
    void setSource(const QString &source);
    QSize size() const { return m_size; }

Q_SIGNALS:
    void sourceChanged();
    void sizeChanged();
    void fillChanged();
    void mirroredChanged();

protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *data) override;

private:
    void look(const QString &name);

    QString m_source;
    QSize m_size;
    QImage m_image;
    bool m_new = false;
    bool m_fill = false;
    bool m_mirrored = false;
};

} // namespace ferrix
