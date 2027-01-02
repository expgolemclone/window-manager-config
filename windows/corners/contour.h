#pragma once

#include <algorithm>
#include <array>

namespace corners {

struct Point {
    float x, y;
};

// Two reflected cubics approximate x³ + y³ = 1 on the unit quadrant.
// The first three points are collinear, so the straight edge joins at zero
// curvature. Reflection about the diagonal preserves curvature at the join.
template <class Sink>
constexpr void contour(Sink& sink, float width, float height, std::array<float, 4> radii,
             std::array<float, 4> inset = {}) {
    constexpr float k = 0.793700526f;  // 2^(-1/3)
    constexpr float a = 0.273f;
    constexpr float b = 2 * k - 1;     // diagonal tangent
    const auto [l, t, r, d] = inset;
    if (l + r >= width || t + d >= height) return;
    const float limit = (std::min)(width, height) / 2;
    auto radius = [&](int i, float offset) {
        return (std::max)(0.f, (std::min)(radii[i], limit) - offset);
    };
    const float tl = radius(0, (std::max)(l, t));
    const float tr = radius(1, (std::max)(r, t));
    const float br = radius(2, (std::max)(r, d));
    const float bl = radius(3, (std::max)(l, d));
    auto corner = [&](Point c, Point u, Point v) {
        auto p = [&](float x, float y) -> Point {
            return {c.x + x*u.x + y*v.x, c.y + x*u.y + y*v.y};
        };
        sink.line(p(0, 1));
        if (u.x || u.y) {
            sink.cubic(p(a, 1), p(b, 1), p(k, k));
            sink.cubic(p(1, b), p(1, a), p(1, 0));
        }
    };
    sink.begin({l + tl, t});
    corner({width - r - tr, t + tr}, {tr, 0}, {0, -tr});
    corner({width - r - br, height - d - br}, {0, br}, {br, 0});
    corner({l + bl, height - d - bl}, {-bl, 0}, {0, bl});
    corner({l + tl, t + tl}, {0, -tl}, {-tl, 0});
    sink.close();
}

} // namespace corners
