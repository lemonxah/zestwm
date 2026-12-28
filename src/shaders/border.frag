precision highp float;

uniform vec2 size;
uniform float alpha;
uniform vec4 colour;
uniform vec4 shape;
uniform float radius;
uniform vec4 hole;
uniform float inner;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

float outside(vec2 at, vec4 area, float corner) {
    vec2 middle = area.zw * 0.5;
    vec2 past = abs(at - area.xy - middle) - middle + corner;
    return length(max(past, 0.0)) + min(max(past.x, past.y), 0.0) - corner;
}

void main() {
    vec2 at = v_coords * size;
    float whole = clamp(0.5 - outside(at, shape, radius), 0.0, 1.0);
    float empty = clamp(0.5 - outside(at, hole, inner), 0.0, 1.0);
    gl_FragColor = colour * whole * (1.0 - empty) * alpha;
}
