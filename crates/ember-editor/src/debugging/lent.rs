//! The renderer, lent to a game that runs on a stack of its own
//! (ADR-163): every call passes through to whoever was lent last. It is
//! [`ember_servers::Canvas`] with the target behind a pointer.

use super::Link;
use ember_core::math::Rect;
use ember_core::{Color, Image};
use ember_servers::{
    BlendMode, Camera2d, Circle, FontId, Light, Material, Outlines, Picture, RenderFeature,
    RenderingServer, ServerError, ShaderCode, ShaderId, SpriteFx, TextMetrics, TextureFilter,
    TextureId,
};
use glam::{Affine2, Vec2};
use std::rc::Rc;

pub(super) struct Lent(pub Rc<Link>);

impl Lent {
    fn server(&self) -> &dyn RenderingServer {
        // SAFETY: `Link::renderer` is set only for the length of one
        // turn of the game, during which its lender is blocked.
        unsafe { &*self.0.lent().as_ptr() }
    }

    fn server_mut(&mut self) -> &mut dyn RenderingServer {
        // SAFETY: as above, and `&mut self` keeps this the only one.
        unsafe { &mut *self.0.lent().as_ptr() }
    }
}

impl RenderingServer for Lent {
    fn begin_frame(&mut self, viewport: Rect) {
        self.server_mut().begin_frame(viewport);
    }
    fn end_frame(&mut self) {
        self.server_mut().end_frame();
    }
    fn set_clear_color(&mut self, color: Color) {
        self.server_mut().set_clear_color(color);
    }
    fn draw_count(&self) -> u64 {
        self.server().draw_count()
    }
    fn pixel_density(&self) -> f32 {
        self.server().pixel_density()
    }
    fn read_back(&mut self, area: Rect) -> Option<Image> {
        self.server_mut().read_back(area)
    }
    fn wait_for_gpu(&mut self) {
        self.server_mut().wait_for_gpu();
    }
    fn frame_stats(&self) -> ember_servers::RenderStats {
        self.server().frame_stats()
    }
    fn viewport(&self) -> Rect {
        self.server().viewport()
    }
    fn set_camera(&mut self, camera: Camera2d) {
        self.server_mut().set_camera(camera);
    }
    fn camera(&self) -> Camera2d {
        self.server().camera()
    }
    fn set_z(&mut self, z: f32) {
        self.server_mut().set_z(z);
    }
    fn current_z(&self) -> f32 {
        self.server().current_z()
    }
    fn push_clip_rect(&mut self, rect: Rect) {
        self.server_mut().push_clip_rect(rect);
    }
    fn pop_clip_rect(&mut self) {
        self.server_mut().pop_clip_rect();
    }
    fn clip_rect(&self) -> Option<Rect> {
        self.server().clip_rect()
    }
    fn visible_area(&self) -> Option<Rect> {
        self.server().visible_area()
    }
    fn push_transform(&mut self, t: Affine2) {
        self.server_mut().push_transform(t);
    }
    fn pop_transform(&mut self) {
        self.server_mut().pop_transform();
    }
    fn transform(&self) -> Affine2 {
        self.server().transform()
    }
    fn draw_rect(&mut self, rect: Rect, color: Color) {
        self.server_mut().draw_rect(rect, color);
    }
    fn draw_rect_outline(&mut self, rect: Rect, thickness: f32, color: Color) {
        self.server_mut().draw_rect_outline(rect, thickness, color);
    }
    fn draw_rect_rounded(&mut self, rect: Rect, radius: f32, color: Color) {
        self.server_mut().draw_rect_rounded(rect, radius, color);
    }
    fn draw_rect_rounded_outline(&mut self, rect: Rect, radius: f32, thickness: f32, color: Color) {
        self.server_mut()
            .draw_rect_rounded_outline(rect, radius, thickness, color);
    }
    fn draw_rect_soft(&mut self, rect: Rect, radius: f32, softness: f32, color: Color) {
        self.server_mut()
            .draw_rect_soft(rect, radius, softness, color);
    }
    fn draw_rect_rotated(&mut self, rect: Rect, rotation_radians: f32, color: Color) {
        self.server_mut()
            .draw_rect_rotated(rect, rotation_radians, color);
    }
    fn draw_circle(&mut self, center: Vec2, radius: f32, color: Color) {
        self.server_mut().draw_circle(center, radius, color);
    }
    fn draw_circle_outline(&mut self, center: Vec2, radius: f32, thickness: f32, color: Color) {
        self.server_mut()
            .draw_circle_outline(center, radius, thickness, color);
    }
    fn draw_circles(&mut self, circles: &[Circle]) {
        self.server_mut().draw_circles(circles);
    }
    fn draw_dots(&mut self, texture: TextureId, dots: &[Circle]) {
        self.server_mut().draw_dots(texture, dots);
    }
    fn draw_regular_polygon(
        &mut self,
        center: Vec2,
        sides: u8,
        radius: f32,
        rotation: f32,
        color: Color,
    ) {
        self.server_mut()
            .draw_regular_polygon(center, sides, radius, rotation, color);
    }
    fn draw_regular_polygon_outline(
        &mut self,
        center: Vec2,
        sides: u8,
        radius: f32,
        rotation: f32,
        thickness: f32,
        color: Color,
    ) {
        self.server_mut()
            .draw_regular_polygon_outline(center, sides, radius, rotation, thickness, color);
    }
    fn draw_arc(
        &mut self,
        center: Vec2,
        radius: f32,
        start: f32,
        sweep: f32,
        thickness: f32,
        segments: u8,
        color: Color,
    ) {
        self.server_mut()
            .draw_arc(center, radius, start, sweep, thickness, segments, color);
    }
    fn draw_ellipse(&mut self, center: Vec2, radii: Vec2, rotation: f32, color: Color) {
        self.server_mut()
            .draw_ellipse(center, radii, rotation, color);
    }
    fn draw_ellipse_outline(
        &mut self,
        center: Vec2,
        radii: Vec2,
        rotation: f32,
        thickness: f32,
        color: Color,
    ) {
        self.server_mut()
            .draw_ellipse_outline(center, radii, rotation, thickness, color);
    }
    fn draw_line(&mut self, a: Vec2, b: Vec2, thickness: f32, color: Color) {
        self.server_mut().draw_line(a, b, thickness, color);
    }
    fn draw_triangle(&mut self, a: Vec2, b: Vec2, c: Vec2, color: Color) {
        self.server_mut().draw_triangle(a, b, c, color);
    }
    fn draw_triangles(&mut self, vertices: &[ember_servers::ColorVertex]) {
        self.server_mut().draw_triangles(vertices);
    }
    fn draw_mesh(
        &mut self,
        texture: TextureId,
        vertices: &[ember_servers::MeshVertex],
        indices: &[u16],
    ) {
        self.server_mut().draw_mesh(texture, vertices, indices);
    }
    fn draw_sprite(&mut self, texture: TextureId, dst: Rect, src: Option<Rect>, tint: Color) {
        self.server_mut().draw_sprite(texture, dst, src, tint);
    }
    fn draw_sprite_fx(
        &mut self,
        texture: TextureId,
        dst: Rect,
        src: Option<Rect>,
        tint: Color,
        fx: SpriteFx,
    ) {
        self.server_mut()
            .draw_sprite_fx(texture, dst, src, tint, fx);
    }
    fn draw_normal_map(&mut self, normal: TextureId, dst: Rect, src: Option<Rect>) {
        self.server_mut().draw_normal_map(normal, dst, src);
    }
    fn set_blend(&mut self, blend: BlendMode) {
        self.server_mut().set_blend(blend);
    }
    fn blend(&self) -> BlendMode {
        self.server().blend()
    }
    fn begin_picture(&mut self, picture: Picture, width: u32, height: u32, clear: Color) -> bool {
        self.server_mut()
            .begin_picture(picture, width, height, clear)
    }
    fn begin_scaled_picture(
        &mut self,
        picture: Picture,
        width: u32,
        height: u32,
        scale: u32,
        clear: Color,
    ) -> bool {
        self.server_mut()
            .begin_scaled_picture(picture, width, height, scale, clear)
    }
    fn end_picture(&mut self) {
        self.server_mut().end_picture();
    }
    fn draw_picture(&mut self, picture: Picture, dst: Rect) {
        self.server_mut().draw_picture(picture, dst);
    }
    fn draw_lights(&mut self, ambient: Color, lights: &[Light], shadows: &[Outlines]) {
        self.server_mut().draw_lights(ambient, lights, shadows);
    }
    fn draw_unlit(&mut self, ambient: Color, lights: &[Light], shadows: &[Outlines]) {
        self.server_mut().draw_unlit(ambient, lights, shadows);
    }
    fn create_shader(&mut self, code: &ShaderCode) -> Result<ShaderId, ServerError> {
        self.server_mut().create_shader(code)
    }
    fn destroy_shader(&mut self, id: ShaderId) {
        self.server_mut().destroy_shader(id);
    }
    fn draw_sprite_material(
        &mut self,
        texture: TextureId,
        dst: Rect,
        src: Option<Rect>,
        tint: Color,
        material: &Material,
    ) {
        self.server_mut()
            .draw_sprite_material(texture, dst, src, tint, material);
    }
    fn begin_layer(&mut self, area: Rect) -> bool {
        self.server_mut().begin_layer(area)
    }
    fn end_layer(&mut self, material: &Material) {
        self.server_mut().end_layer(material);
    }
    fn draw_screen_material(&mut self, area: Rect, material: &Material) {
        self.server_mut().draw_screen_material(area, material);
    }
    fn draw_text(&mut self, text: &str, pos: Vec2, size: f32, color: Color) {
        self.server_mut().draw_text(text, pos, size, color);
    }
    fn draw_text_with_font(
        &mut self,
        font: FontId,
        text: &str,
        pos: Vec2,
        size: f32,
        color: Color,
    ) {
        self.server_mut()
            .draw_text_with_font(font, text, pos, size, color);
    }
    fn measure_text(&self, text: &str, size: f32) -> TextMetrics {
        self.server().measure_text(text, size)
    }
    fn measure_text_with_font(&self, font: FontId, text: &str, size: f32) -> TextMetrics {
        self.server().measure_text_with_font(font, text, size)
    }
    fn set_default_font(&mut self, font: Option<FontId>) {
        self.server_mut().set_default_font(font);
    }
    fn create_texture(&mut self, image: &Image) -> Result<TextureId, ServerError> {
        self.server_mut().create_texture(image)
    }
    fn destroy_texture(&mut self, id: TextureId) {
        self.server_mut().destroy_texture(id);
    }
    fn set_texture_filter(&mut self, id: TextureId, filter: TextureFilter) {
        self.server_mut().set_texture_filter(id, filter);
    }
    fn update_texture(&mut self, id: TextureId, x: u32, y: u32, image: &Image) -> bool {
        self.server_mut().update_texture(id, x, y, image)
    }
    fn create_font(&mut self, bytes: &[u8]) -> Result<FontId, ServerError> {
        self.server_mut().create_font(bytes)
    }
    fn destroy_font(&mut self, id: FontId) {
        self.server_mut().destroy_font(id);
    }
    fn supports(&self, feature: RenderFeature) -> bool {
        self.server().supports(feature)
    }
}
