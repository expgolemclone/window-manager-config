#pragma once

#include "contour.h"
#include <d2d1.h>
#include <winrt/Windows.Graphics.h>

// Windows.Graphics.Interop.h isn't in the Windhawk SDK.
struct GeometryInterop : IUnknown {
    virtual HRESULT STDMETHODCALLTYPE GetGeometry(ID2D1Geometry**) = 0;
    virtual HRESULT STDMETHODCALLTYPE TryGetGeometryUsingFactory(ID2D1Factory*, ID2D1Geometry**) = 0;
};
template <> inline constexpr winrt::guid winrt::impl::guid_v<GeometryInterop>{
    0x0657AF73, 0x53FD, 0x47CF, {0x84, 0xFF, 0xC8, 0x49, 0x2D, 0x2A, 0x80, 0xA3}
};

namespace corners {

#ifdef CORNERS_WINUI3
namespace comp = winrt::Microsoft::UI::Composition;
#else
namespace comp = winrt::Windows::UI::Composition;
#endif
using Preview = Hosting::ElementCompositionPreview;
using Object = winrt::Windows::Foundation::IInspectable;

struct Sink {
    winrt::com_ptr<ID2D1GeometrySink> path;
    void begin(Point p) { path->BeginFigure({p.x, p.y}, D2D1_FIGURE_BEGIN_FILLED); }
    void line(Point p) { path->AddLine({p.x, p.y}); }
    void cubic(Point a, Point b, Point c) {
        path->AddBezier(D2D1_BEZIER_SEGMENT{{a.x, a.y}, {b.x, b.y}, {c.x, c.y}});
    }
    void close() { path->EndFigure(D2D1_FIGURE_END_CLOSED); }
};

struct Geometry : winrt::implements<Geometry, winrt::Windows::Graphics::IGeometrySource2D,
                                    GeometryInterop> {
    float width, height;
    std::array<float, 4> radii, inset;
    Geometry(float w, float h, std::array<float, 4> r, std::array<float, 4> i)
        : width(w), height(h), radii(r), inset(i) {}

    HRESULT STDMETHODCALLTYPE GetGeometry(ID2D1Geometry** result) noexcept override {
        winrt::com_ptr<ID2D1Factory> factory;
        HRESULT hr = D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, factory.put());
        return FAILED(hr) ? hr : TryGetGeometryUsingFactory(factory.get(), result);
    }
    HRESULT STDMETHODCALLTYPE TryGetGeometryUsingFactory(ID2D1Factory* factory,
                                                         ID2D1Geometry** result) noexcept override {
        *result = nullptr;
        winrt::com_ptr<ID2D1PathGeometry> geometry;
        HRESULT hr = factory->CreatePathGeometry(geometry.put());
        if (FAILED(hr)) return hr;
        Sink sink;
        hr = geometry->Open(sink.path.put());
        if (FAILED(hr)) return hr;
        sink.path->SetFillMode(D2D1_FILL_MODE_ALTERNATE);
        contour(sink, width, height, radii);
        if (inset != std::array<float, 4>{}) contour(sink, width, height, radii, inset);
        hr = sink.path->Close();
        if (SUCCEEDED(hr)) *result = geometry.detach();
        return hr;
    }
};

// The styler owns one of these per matched element. Never take over a clip
// or a hand-in visual belonging to the shell, even on a recycled element.
struct Clip {
    winrt::weak_ref<FrameworkElement> owner;
    winrt::event_token resized{};
    comp::CompositionGeometricClip clip{nullptr};
    comp::ShapeVisual frame{nullptr};
    comp::CompositionPathGeometry outline{nullptr}, ring{nullptr};
    std::array<float, 4> radii{}, inset{};
    float capsuleHeight = 0;

#ifdef CORNERS_TASKBAR
    UIElement::GotFocus_revoker gotFocus;
    UIElement::LostFocus_revoker lostFocus;

    // Inactive Task View islands retain a focused item. Only the active island
    // raises routed focus events. Paint both states on the same curved path.
    void trackFocus(UIElement const& item, comp::CompositionColorBrush const& ink,
                    Media::SolidColorBrush const& active) {
        auto paint = [ink](auto color) {
            return [ink, color](Object const&, RoutedEventArgs const&) noexcept {
                try {
                    ink.Color(color);
                } catch (const winrt::hresult_error& ex) {
                    Wh_Log(L"Frame focus: %08X", ex.code());
                }
            };
        };
        gotFocus = item.GotFocus(winrt::auto_revoke, paint(active.Color()));
        lostFocus = item.LostFocus(winrt::auto_revoke, paint(ink.Color()));
    }
#endif

    void resize(float w, float h) {
        if (w <= 0 || h <= 0) return;
        auto corners = radii;
        if (h <= capsuleHeight) corners.fill(h / 2);
        outline.Path(comp::CompositionPath(winrt::make<Geometry>(
            w, h, corners, std::array<float, 4>{})));
        if (frame) {
            ring.Path(comp::CompositionPath(winrt::make<Geometry>(w, h, corners, inset)));
            frame.Size({w, h});
        }
    }

    ~Clip() {
        if (auto element = owner.get()) {
            if (resized) element.SizeChanged(resized);
            try {
                auto visual = Preview::GetElementVisual(element);
                if (clip && visual.Clip() == clip) visual.Clip(nullptr);
                if (frame && Preview::GetElementChildVisual(element) == frame)
                    Preview::SetElementChildVisual(element, nullptr);
            } catch (const winrt::hresult_error&) {
                // Its XAML island may already have closed.
            }
        }
    }
};

template <class Groups>
Object* literal(Groups& groups, DependencyProperty const& dp) {
    for (auto& [_, rules] : groups) {
        auto it = rules.find(dp);
        if (it == rules.end() || it->second.size() != 1) continue;
        auto value = it->second.find(L"");
        if (value != it->second.end()) return std::get_if<Object>(&value->second);
    }
    return nullptr;
}

template <class T, class Groups>
std::shared_ptr<Clip> attach(FrameworkElement const& element, Groups& groups) {
    auto radius = literal(groups, T::CornerRadiusProperty());
    if (!radius || !*radius) return {};
    auto r = winrt::unbox_value<CornerRadius>(*radius);
    if (r == CornerRadius{}) return {};
    auto visual = Preview::GetElementVisual(element);
    if (visual.Clip()) return {};
    auto compositor = visual.Compositor();
    auto state = std::make_shared<Clip>();
    state->owner = element;
    state->radii = {float(r.TopLeft), float(r.TopRight), float(r.BottomRight), float(r.BottomLeft)};
#ifdef CORNERS_LAUNCHER
    if (auto compact = literal(groups, FrameworkElement::MinHeightProperty()); compact && *compact)
        state->capsuleHeight = float(winrt::unbox_value<double>(*compact));
#endif
    state->outline = compositor.CreatePathGeometry();
    state->clip = compositor.CreateGeometricClip(state->outline);
    auto thickness = literal(groups, T::BorderThicknessProperty());
    auto brush = literal(groups, T::BorderBrushProperty());
    if (thickness && *thickness && brush && *brush) {
        auto t = winrt::unbox_value<Thickness>(*thickness);
        if (t != Thickness{}) {
            auto solid = brush->template try_as<Media::SolidColorBrush>();
            if (!solid || Preview::GetElementChildVisual(element)) return {};
            state->inset = {float(t.Left), float(t.Top), float(t.Right), float(t.Bottom)};
            state->ring = compositor.CreatePathGeometry();
            auto shape = compositor.CreateSpriteShape(state->ring);
            auto ink = compositor.CreateColorBrush(solid.Color());
#ifdef CORNERS_TASKBAR
            auto focus = literal(groups, FrameworkElement::FocusVisualPrimaryBrushProperty());
            if (focus && *focus) {
                if (auto active = focus->template try_as<Media::SolidColorBrush>()) {
                    state->trackFocus(element, ink, active);
                    *focus = Media::SolidColorBrush(winrt::Windows::UI::Colors::Transparent());
                }
            }
#endif
            shape.FillBrush(ink);
            state->frame = compositor.CreateShapeVisual();
            state->frame.Shapes().Append(shape);
        }
    }
    state->resize(float(element.ActualWidth()), float(element.ActualHeight()));
    state->resized = element.SizeChanged([weak = std::weak_ptr(state)](
        auto const&, SizeChangedEventArgs const& args) noexcept {
        try {
            if (auto self = weak.lock()) {
                auto size = args.NewSize();
                self->resize(size.Width, size.Height);
            }
        } catch (const winrt::hresult_error& ex) {
            Wh_Log(L"Corner resize: %08X", ex.code());
        }
    });
    auto square = winrt::box_value(CornerRadius{});
    auto flat = winrt::box_value(Thickness{});
    if (state->frame) Preview::SetElementChildVisual(element, state->frame);
    visual.Clip(state->clip);
    // Use the styler's normal write/restore path, without clipping the
    // superellipse a second time with the native circular corner.
    *radius = square;
    if (state->frame) *thickness = flat;
    return state;
}

template <class Groups>
std::shared_ptr<Clip> apply(FrameworkElement const& element, Groups& groups) {
    try {
        using namespace Controls;
        if (element.try_as<Grid>()) return attach<Grid>(element, groups);
        if (element.try_as<Border>()) return attach<Border>(element, groups);
        if (element.try_as<StackPanel>()) return attach<StackPanel>(element, groups);
        if (element.try_as<ContentPresenter>()) return attach<ContentPresenter>(element, groups);
        if (element.try_as<Control>()) return attach<Control>(element, groups);
    } catch (const winrt::hresult_error& ex) {
        Wh_Log(L"Corner clip: %08X", ex.code());
    }
    return {};
}

} // namespace corners
