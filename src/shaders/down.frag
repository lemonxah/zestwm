precision highp float;

uniform sampler2D tex;
uniform vec2 reach;
varying vec2 at;

void main() {
    vec4 sum = texture2D(tex, at) * 4.0;
    sum += texture2D(tex, at - reach);
    sum += texture2D(tex, at + reach);
    sum += texture2D(tex, at + vec2(reach.x, -reach.y));
    sum += texture2D(tex, at + vec2(-reach.x, reach.y));
    gl_FragColor = sum / 8.0;
}
