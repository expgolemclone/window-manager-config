#include "../../windows/corners/contour.h"

using corners::Point;

struct Trace {
    Point last{};
    struct Segment { Point start, a, b, end; };
    std::array<Segment, 8> segments{};
    int count = 0;

    constexpr void begin(Point p) { last = p; }
    constexpr void line(Point p) { last = p; }
    constexpr void cubic(Point a, Point b, Point end) {
        segments[count++] = {last, a, b, end};
        last = end;
    }
    constexpr void close() {}
};

constexpr Trace dock(float stroke) {
    Trace trace;
    corners::contour(trace, 320, 70, {24, 0, 0, 24}, {stroke, stroke, 0, stroke});
    return trace;
}

constexpr auto outer = dock(0);
constexpr auto inner = dock(1);
static_assert(outer.count == 4 && inner.count == 4); // No rounding across a seam.
static_assert(inner.segments[0].start.x == outer.segments[0].start.x);
static_assert(inner.segments[1].end.y == outer.segments[1].end.y);

constexpr bool continuous() {
    Trace trace;
    corners::contour(trace, 642, 66, {66, 66, 66, 66});
    if (trace.count != 8) return false;
    auto [start, a, b, mid] = trace.segments[0];
    auto [join, c, d, end] = trace.segments[1];
    // At each straight edge the first and second derivatives are parallel.
    if (start.y != a.y || a.y != b.y || end.x != c.x || c.x != d.x) return false;
    if (start.x != 609 || end.y != 33 || mid.x != join.x || mid.y != join.y) return false;
    for (int i = 0; i <= 100; ++i) {
        double t = i / 100.0, s = 1 - t;
        auto at = [&](double p, double q, double r, double u) {
            return s*s*s*p + 3*s*t*(s*q + t*r) + t*t*t*u;
        };
        double x = (at(start.x, a.x, b.x, mid.x) - start.x) / 33;
        double y = (end.y - at(start.y, a.y, b.y, mid.y)) / 33;
        double norm3 = x*x*x + y*y*y;
        if (norm3 < 0.9994 || norm3 > 1.0006) return false;
    }
    return true;
}

static_assert(continuous());
