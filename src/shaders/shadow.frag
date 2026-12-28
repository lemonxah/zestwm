precision highp float;

uniform vec2 size;
uniform float alpha;
uniform vec4 colour;
uniform vec4 shape;
uniform float radius;
uniform float range;
uniform float power;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

void main() {
    vec2 middle = shape.zw * 0.5;
    vec2 past = abs(v_coords * size - shape.xy - middle) - middle + radius;
    float outside = length(max(past, 0.0)) + min(max(past.x, past.y), 0.0) - radius;
    float shade = pow(clamp(1.0 - outside / range, 0.0, 1.0), power);
    gl_FragColor = colour * shade * clamp(outside + 0.5, 0.0, 1.0) * alpha;
}
