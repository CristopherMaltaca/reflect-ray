# Run in the SketchUp Ruby Console with:
# load 'D:/arquitetura/sketchup_exporter.rb'
require 'json'

module ArchvizExporter
  module_function

  # SketchUp inches, Z-up -> meters, Y-up.
  def point(p)
    [p.x.to_f * 0.0254, p.z.to_f * 0.0254, -p.y.to_f * 0.0254]
  end

  def direction(v)
    [v.x.to_f, v.z.to_f, -v.y.to_f]
  end

  def walk(entities, transform, inherited, triangles, materials, indices)
    entities.each do |entity|
      next if entity.hidden?
      next if entity.respond_to?(:layer) && !entity.layer.visible?
      case entity
      when Sketchup::Face
        material = entity.material || inherited
        color = material ? material.color : nil
        rgb = color ? [color.red, color.green, color.blue].map { |v| (v / 255.0) ** 2.2 } : [0.75, 0.75, 0.75]
        name = material ? material.display_name.downcase : ''
        kind = if name.match?(/vidro|glass/)
                 2
               elsif name.match?(/metal|mirror|espelho/)
                 1
               else
                 0
               end
        key = [rgb.map { |v| v.round(4) }, kind]
        index = indices[key] ||= begin
          materials << { color: rgb, kind: kind }
          materials.length - 1
        end
        mesh = entity.mesh(0)
        mesh.polygons.each do |polygon|
          points = polygon.map { |i| point(mesh.point_at(i.abs).transform(transform)) }
          (1...(points.length - 1)).each do |i|
            triangles << { vertices: [points[0], points[i], points[i + 1]], material: index }
          end
        end
      when Sketchup::Group
        walk(entity.entities, transform * entity.transformation, entity.material || inherited, triangles, materials, indices)
      when Sketchup::ComponentInstance
        walk(entity.definition.entities, transform * entity.transformation, entity.material || inherited, triangles, materials, indices)
      end
    end
  end

  def export
    model = Sketchup.active_model
    view = model.active_view
    camera = view.camera
    raise 'Use uma câmera em perspectiva.' unless camera.perspective?
    triangles = []
    materials = []
    walk(model.entities, Geom::Transformation.new, nil, triangles, materials, {})
    sun = model.shadow_info['SunDirection']
    sun = Geom::Vector3d.new(0, 0, 1) if !sun || sun.length < 0.0001
    fov = camera.fov
    unless camera.fov_is_height?
      aspect = view.vpwidth.to_f / [view.vpheight, 1].max
      fov = 2 * Math.atan(Math.tan(fov * Math::PI / 360) / aspect) * 180 / Math::PI
    end
    scene = {
      materials: materials, triangles: triangles, spheres: [],
      camera: { eye: point(camera.eye), target: point(camera.target), up: direction(camera.up), fov: fov },
      sun: direction(sun)
    }
    path = UI.savepanel('Exportar cena', nil, 'scene.json')
    return unless path
    File.write(path, JSON.generate(scene))
    UI.messagebox("Cena exportada: #{path}")
  end
end

ArchvizExporter.export
