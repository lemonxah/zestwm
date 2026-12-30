precision highp float;

uniform vec2 size;
uniform float alpha;
uniform vec4 colour;
uniform vec4 shape;
uniform vec4 corners;
uniform vec4 thrown;
uniform vec4 thrown_corners;
uniform vec4 clip;
uniform vec4 clip_corners;
uniform float range;
uniform float power;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

float outside(vec2 at, vec4 area, vec4 round_by) {
    vec2 middle = area.zw * 0.5;
    vec2 from = at - area.xy - middle;
    vec2 side = from.x < 0.0 ? round_by.xw : round_by.yz;
    float corner = from.y < 0.0 ? side.x : side.y;
    vec2 past = abs(from) - middle + corner;
    return length(max(past, 0.0)) + min(max(past.x, past.y), 0.0) - corner;
}

void main() {
    vec2 at = v_coords * size;
    float away = outside(at, thrown, thrown_corners);
    float shade = clamp(0.5 - away, 0.0, 1.0);
    if (range >= 0.5) {
        shade = pow(clamp(1.0 - away / range, 0.0, 1.0), power);
    }
    float cut = clamp(outside(at, shape, corners) + 0.5, 0.0, 1.0);
    float kept = clamp(0.5 - outside(at, clip, clip_corners), 0.0, 1.0);
    gl_FragColor = colour * shade * cut * kept * alpha;
}
