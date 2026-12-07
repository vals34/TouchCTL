//! YUV420 frame on an OpenGL 3.1+ context. GLSL 140, no Vulkan, no GL 4.

use glow::HasContext;

pub const VERT_SRC: &str = r#"#version 140
in vec2 a_pos;
in vec2 a_uv;
out vec2 v_uv;
void main() {
    v_uv = a_uv;
    gl_Position = vec4(a_pos, 0.0, 1.0);
}
"#;

pub const FRAG_SRC: &str = r#"#version 140
in vec2 v_uv;
out vec4 frag_color;
uniform sampler2D tex_y;
uniform sampler2D tex_u;
uniform sampler2D tex_v;
void main() {
    float y = texture(tex_y, v_uv).r;
    float u = texture(tex_u, v_uv).r - 0.5;
    float v = texture(tex_v, v_uv).r - 0.5;
    // Limited-range BT.601, what Android's AVC encoder usually produces.
    float yf = (y - 0.0625) * 1.164;
    frag_color = vec4(
        clamp(yf + 1.596 * v, 0.0, 1.0),
        clamp(yf - 0.392 * u - 0.813 * v, 0.0, 1.0),
        clamp(yf + 2.017 * u, 0.0, 1.0),
        1.0
    );
}
"#;

pub struct VideoRenderer {
    program: Option<glow::Program>,
    vao: Option<glow::VertexArray>,
    vbo: Option<glow::Buffer>,
    tex_y: Option<glow::Texture>,
    tex_u: Option<glow::Texture>,
    tex_v: Option<glow::Texture>,
    loc_y: Option<glow::UniformLocation>,
    loc_u: Option<glow::UniformLocation>,
    loc_v: Option<glow::UniformLocation>,
    error: Option<String>,
    last_w: u32,
    last_h: u32,
}

impl VideoRenderer {
    pub fn new(gl: &glow::Context) -> Self {
        match unsafe { Self::build(gl) } {
            Ok(renderer) => renderer,
            Err(err) => Self {
                program: None,
                vao: None,
                vbo: None,
                tex_y: None,
                tex_u: None,
                tex_v: None,
                loc_y: None,
                loc_u: None,
                loc_v: None,
                error: Some(err),
                last_w: 0,
                last_h: 0,
            },
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn destroy(&mut self, gl: &glow::Context) {
        unsafe {
            if let Some(program) = self.program.take() {
                gl.delete_program(program);
            }
            if let Some(vao) = self.vao.take() {
                gl.delete_vertex_array(vao);
            }
            if let Some(vbo) = self.vbo.take() {
                gl.delete_buffer(vbo);
            }
            for tex in [self.tex_y.take(), self.tex_u.take(), self.tex_v.take()]
                .into_iter()
                .flatten()
            {
                gl.delete_texture(tex);
            }
        }
    }

    /// `view_w` / `view_h` are the current GL viewport in pixels.
    /// The frame is top-down I420; UVs put the first row at the top of the quad
    /// because `tex_image_2d` treats the first byte as the lower-left corner.
    pub fn paint(
        &mut self,
        gl: &glow::Context,
        view_w: i32,
        view_h: i32,
        frame: Option<&touchctl_core::VideoFrame>,
    ) {
        let (Some(program), Some(vao), Some(vbo)) = (self.program, self.vao, self.vbo) else {
            return;
        };
        unsafe {
            gl.disable(glow::BLEND);
            gl.disable(glow::DEPTH_TEST);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            if let Some(frame) = frame {
                if let Err(err) = upload(gl, self.tex_y, self.tex_u, self.tex_v, frame) {
                    self.error = Some(err);
                    return;
                }
                self.last_w = frame.width;
                self.last_h = frame.height;
            }
            let (Some(tex_y), Some(tex_u), Some(tex_v)) = (self.tex_y, self.tex_u, self.tex_v)
            else {
                return;
            };
            let (fw, fh) = frame
                .map(|frame| (frame.width, frame.height))
                .unwrap_or((self.last_w, self.last_h));
            if fw == 0 || fh == 0 || view_w <= 0 || view_h <= 0 {
                return;
            }
            let placed = touchctl_core::geom::letterbox(
                touchctl_core::geom::Size {
                    width: view_w as u32,
                    height: view_h as u32,
                },
                touchctl_core::geom::Size {
                    width: fw,
                    height: fh,
                },
            );
            let verts = quad(placed, view_w as u32, view_h as u32);
            gl.use_program(Some(program));
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck_bytes(&verts),
                glow::DYNAMIC_DRAW,
            );
            bind_plane(gl, 0, tex_y, self.loc_y.as_ref());
            bind_plane(gl, 1, tex_u, self.loc_u.as_ref());
            bind_plane(gl, 2, tex_v, self.loc_v.as_ref());
            gl.draw_arrays(glow::TRIANGLES, 0, 6);
            gl.bind_vertex_array(None);
            gl.use_program(None);
        }
    }

    unsafe fn build(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let program = gl.create_program().map_err(|err| err.to_string())?;
            let vs = compile(gl, glow::VERTEX_SHADER, VERT_SRC)?;
            let fs = compile(gl, glow::FRAGMENT_SHADER, FRAG_SRC)?;
            gl.attach_shader(program, vs);
            gl.attach_shader(program, fs);
            gl.bind_attrib_location(program, 0, "a_pos");
            gl.bind_attrib_location(program, 1, "a_uv");
            gl.link_program(program);
            gl.delete_shader(vs);
            gl.delete_shader(fs);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            let vao = gl.create_vertex_array().map_err(|err| err.to_string())?;
            let vbo = gl.create_buffer().map_err(|err| err.to_string())?;
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            let stride = 4 * 4;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, stride, 8);
            gl.bind_vertex_array(None);
            let tex_y = texture(gl)?;
            let tex_u = texture(gl)?;
            let tex_v = texture(gl)?;
            Ok(Self {
                loc_y: gl.get_uniform_location(program, "tex_y"),
                loc_u: gl.get_uniform_location(program, "tex_u"),
                loc_v: gl.get_uniform_location(program, "tex_v"),
                program: Some(program),
                vao: Some(vao),
                vbo: Some(vbo),
                tex_y: Some(tex_y),
                tex_u: Some(tex_u),
                tex_v: Some(tex_v),
                error: None,
                last_w: 0,
                last_h: 0,
            })
        }
    }
}

fn bytemuck_bytes(verts: &[f32]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(verts.as_ptr().cast(), std::mem::size_of_val(verts)) }
}

fn quad(placed: touchctl_core::geom::PxRect, view_w: u32, view_h: u32) -> [f32; 24] {
    let x0 = (placed.x as f32 / view_w as f32) * 2.0 - 1.0;
    let x1 = ((placed.x as f32 + placed.width as f32) / view_w as f32) * 2.0 - 1.0;
    let y_top = 1.0 - (placed.y as f32 / view_h as f32) * 2.0;
    let y_bot = 1.0 - ((placed.y as f32 + placed.height as f32) / view_h as f32) * 2.0;
    // v = 0 at the top of the quad (first uploaded row, stored at GL v = 0).
    [
        x0, y_top, 0.0, 0.0, x0, y_bot, 0.0, 1.0, x1, y_bot, 1.0, 1.0, x0, y_top, 0.0, 0.0, x1,
        y_bot, 1.0, 1.0, x1, y_top, 1.0, 0.0,
    ]
}

unsafe fn compile(gl: &glow::Context, kind: u32, source: &str) -> Result<glow::Shader, String> {
    unsafe {
        let shader = gl.create_shader(kind).map_err(|err| err.to_string())?;
        gl.shader_source(shader, source);
        gl.compile_shader(shader);
        if !gl.get_shader_compile_status(shader) {
            return Err(gl.get_shader_info_log(shader));
        }
        Ok(shader)
    }
}

unsafe fn texture(gl: &glow::Context) -> Result<glow::Texture, String> {
    unsafe {
        let tex = gl.create_texture().map_err(|err| err.to_string())?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::LINEAR as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MAG_FILTER,
            glow::LINEAR as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_S,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_T,
            glow::CLAMP_TO_EDGE as i32,
        );
        Ok(tex)
    }
}

unsafe fn upload(
    gl: &glow::Context,
    tex_y: Option<glow::Texture>,
    tex_u: Option<glow::Texture>,
    tex_v: Option<glow::Texture>,
    frame: &touchctl_core::VideoFrame,
) -> Result<(), String> {
    unsafe {
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        plane(
            gl,
            tex_y,
            frame.width as i32,
            frame.height as i32,
            frame.y_stride as i32,
            &frame.y,
        )?;
        plane(
            gl,
            tex_u,
            (frame.width / 2) as i32,
            (frame.height / 2) as i32,
            frame.u_stride as i32,
            &frame.u,
        )?;
        plane(
            gl,
            tex_v,
            (frame.width / 2) as i32,
            (frame.height / 2) as i32,
            frame.v_stride as i32,
            &frame.v,
        )?;
        gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        Ok(())
    }
}

unsafe fn plane(
    gl: &glow::Context,
    tex: Option<glow::Texture>,
    width: i32,
    height: i32,
    stride: i32,
    pixels: &[u8],
) -> Result<(), String> {
    unsafe {
        let Some(tex) = tex else {
            return Err("missing texture".into());
        };
        if width <= 0 || height <= 0 {
            return Err("empty plane".into());
        }
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, stride);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::R8 as i32,
            width,
            height,
            0,
            glow::RED,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(pixels)),
        );
        Ok(())
    }
}

unsafe fn bind_plane(
    gl: &glow::Context,
    unit: u32,
    tex: glow::Texture,
    loc: Option<&glow::UniformLocation>,
) {
    unsafe {
        gl.active_texture(glow::TEXTURE0 + unit);
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.uniform_1_i32(loc, unit as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_shader_is_glsl_140_without_vulkan() {
        assert!(VERT_SRC.contains("#version 140"));
        assert!(FRAG_SRC.contains("#version 140"));
        assert!(!VERT_SRC.contains("#version 330"));
        assert!(!FRAG_SRC.contains("#version 330"));
        let combined = format!("{VERT_SRC}\n{FRAG_SRC}").to_ascii_lowercase();
        assert!(!combined.contains("vulkan"));
    }
}
