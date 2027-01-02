#include "pictures.h"

#include <QtQuick/QQuickWindow>
#include <QtQuick/QSGImageNode>

#include <algorithm>
#include <cstring>
#include <iterator>

namespace ferrix {

static Pictures &pictures()
{
    // Never destroyed: a thread may still have a picture at the very end.
    static auto *all = new Pictures;
    return *all;
}

void showPicture(rust::Str name, uint32_t width, uint32_t height, rust::Slice<const uint8_t> rgbx)
{
    const QString key = QString::fromUtf8(name.data(), qsizetype(name.size()));
    QImage image;
    if (width > 0 && height > 0 && rgbx.size() >= size_t(width) * height * 4) {
        image = QImage(int(width), int(height), QImage::Format_RGBX8888);
        for (uint32_t line = 0; line < height && !image.isNull(); ++line)
            std::memcpy(image.scanLine(int(line)), rgbx.data() + size_t(line) * width * 4, size_t(width) * 4);
    }
    Pictures &all = pictures();
    {
        const QMutexLocker lock(&all.mutex);
        if (image.isNull())
            all.images.remove(key);
        else
            all.images.insert(key, image);
    }
    Q_EMIT all.changed(key);
}

rust::Vec<uint8_t> copyPicture(rust::Str name, uint32_t &width, uint32_t &height)
{
    QImage image;
    {
        Pictures &all = pictures();
        const QMutexLocker lock(&all.mutex);
        image = all.images.value(QString::fromUtf8(name.data(), qsizetype(name.size())));
    }
    rust::Vec<uint8_t> pixels;
    if (image.isNull())
        return pixels;
    width = uint32_t(image.width());
    height = uint32_t(image.height());
    const size_t line = size_t(width) * 4;
    pixels.reserve(line * height);
    for (uint32_t y = 0; y < height; ++y) {
        const uchar *from = image.constScanLine(int(y));
        std::copy(from, from + line, std::back_inserter(pixels));
    }
    return pixels;
}

Video::Video(QQuickItem *parent) : QQuickItem(parent)
{
    setFlag(ItemHasContents);
    setClip(true);
    // The signal comes from other threads, and arrives in this one.
    connect(&pictures(), &Pictures::changed, this, &Video::look, Qt::QueuedConnection);
    connect(this, &Video::fillChanged, this, &QQuickItem::update);
    connect(this, &Video::mirroredChanged, this, &QQuickItem::update);
}

void Video::setSource(const QString &source)
{
    if (source == m_source)
        return;
    m_source = source;
    Q_EMIT sourceChanged();
    look(source);
}

void Video::look(const QString &name)
{
    if (name != m_source)
        return;
    {
        Pictures &all = pictures();
        const QMutexLocker lock(&all.mutex);
        m_image = all.images.value(name);
    }
    m_new = true;
    if (m_image.size() != m_size) {
        m_size = m_image.size();
        Q_EMIT sizeChanged();
    }
    update();
}

QSGNode *Video::updatePaintNode(QSGNode *old, UpdatePaintNodeData *)
{
    auto *node = static_cast<QSGImageNode *>(old);
    if (m_image.isNull() || width() <= 0 || height() <= 0) {
        delete node;
        m_new = true;
        return nullptr;
    }
    if (!node) {
        node = window()->createImageNode();
        node->setOwnsTexture(true);
        node->setFiltering(QSGTexture::Linear);
        m_new = true;
    }
    if (m_new) {
        node->setTexture(window()->createTextureFromImage(m_image, QQuickWindow::TextureIsOpaque));
        m_new = false;
    }
    const QSizeF all(m_image.size());
    const QSizeF room(width(), height());
    if (m_fill) {
        const QSizeF part = room.scaled(all, Qt::KeepAspectRatio);
        node->setSourceRect(QRectF(QPointF((all.width() - part.width()) / 2, (all.height() - part.height()) / 2), part));
        node->setRect(QRectF(QPointF(0, 0), room));
    } else {
        const QSizeF part = all.scaled(room, Qt::KeepAspectRatio);
        node->setSourceRect(QRectF(QPointF(0, 0), all));
        node->setRect(QRectF(QPointF((room.width() - part.width()) / 2, (room.height() - part.height()) / 2), part));
    }
    node->setTextureCoordinatesTransform(m_mirrored ? QSGImageNode::MirrorHorizontally : QSGImageNode::NoTransform);
    return node;
}

} // namespace ferrix
