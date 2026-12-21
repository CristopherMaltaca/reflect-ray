# Build a small furnished bedroom model in the active SketchUp document.
# In SketchUp's Ruby Console run:
#   load 'D:/arquitetura/sketchup_bedroom_test.rb'
# This adds a named group and sets a matching camera. It does not delete model content.
require 'sketchup.rb'

module ArchvizBedroomTest
  extend self

  def material(model, name, rgb)
    item = model.materials[name] || model.materials.add(name)
    item.color = Sketchup::Color.new(*rgb)
    item
  end

  def face(entities, points, mat)
    f = entities.add_face(points)
    if f
      f.material = mat
      f.back_material = mat
    end
    f
  end

  # Coordinates are metres. SketchUp uses Z-up and positive Y toward the back wall.
  def box(entities, x0, y0, z0, x1, y1, z1, mat)
    a = [x0,y0,z0]; b = [x1,y0,z0]; c = [x1,y1,z0]; d = [x0,y1,z0]
    e = [x0,y0,z1]; f = [x1,y0,z1]; g = [x1,y1,z1]; h = [x0,y1,z1]
    [[a,b,f,e],[b,c,g,f],[c,d,h,g],[d,a,e,h],[e,f,g,h],[d,c,b,a]].each do |points|
      face(entities, points, mat)
    end
  end

  def run
    model = Sketchup.active_model
    model.start_operation('Criar quarto de teste ArchViz', true)
    group = model.active_entities.add_group
    group.name = 'Quarto de teste ArchViz'

    wall = material(model, 'Parede marfim', [219,216,205])
    oak = material(model, 'Carvalho natural', [112,78,48])
    cabinet = material(model, 'Armário branco', [235,232,224])
    upholstery = material(model, 'Cabeceira cinza', [145,147,150])
    duvet = material(model, 'Roupa de cama clara', [244,242,236])
    accent = material(model, 'Detalhes grafite', [47,47,46])
    floor = material(model, 'Piso de madeira', [91,77,61])
    mirror = material(model, 'Espelho', [174,182,185])
    tv = material(model, 'Tela desligada', [21,23,27])

    e = group.entities
    # Floor and three visible walls. The front stays open for the camera.
    face(e, [[-2.45,-3,0],[2.45,-3,0],[2.45,4.6,0],[-2.45,4.6,0]], floor)
    face(e, [[-2.45,4.6,0],[-2.45,4.6,2.85],[2.45,4.6,2.85],[2.45,4.6,0]], wall)
    face(e, [[-2.45,-3,0],[-2.45,-3,2.85],[-2.45,4.6,2.85],[-2.45,4.6,0]], oak)
    face(e, [[2.45,-3,0],[2.45,4.6,0],[2.45,4.6,2.85],[2.45,-3,2.85]], wall)

    # Rear door opening and door leaf.
    face(e, [[-2.45,4.6,0],[-2.45,4.6,2.85],[-1.58,4.6,2.85],[-1.58,4.6,0]], oak)
    face(e, [[-0.78,4.6,0],[-0.78,4.6,2.85],[2.45,4.6,2.85],[2.45,4.6,0]], wall)
    face(e, [[-1.58,4.6,2.15],[-1.58,4.6,2.85],[-0.78,4.6,2.85],[-0.78,4.6,2.15]], wall)
    box(e,-1.53,4.53,0.02,-0.83,4.56,2.10,cabinet)
    box(e,-0.91,4.46,0.92,-0.86,4.49,1.00,accent)

    # Wood slat wall on the left.
    box(e,-2.40,-2.0,0.55,-2.34,3.9,1.38,oak)
    13.times do |i|
      y = -1.95 + i * 0.44
      box(e,-2.325,y,0.58,-2.30,y+0.025,1.35,accent)
    end

    # Bed, mattress and two pillows, placed toward the front-left.
    box(e,-1.78,-2.15,0.12,0.52,2.65,0.58,oak)
    box(e,-1.87,2.50,0.48,0.61,2.78,0.76,upholstery)
    box(e,-1.74,-2.02,0.58,0.48,2.45,0.92,duvet)
    box(e,-1.72,-2.02,0.925,0.46,0.65,0.94,upholstery)
    box(e,-1.68,-2.02,0.95,0.42,0.35,0.97,duvet)
    box(e,-1.60,1.50,0.93,-0.66,2.32,1.04,upholstery)
    box(e,-0.60,1.50,0.93,0.34,2.32,1.04,upholstery)
    box(e,-1.82,-2.58,0.05,-1.24,-1.85,0.62,oak)

    # Desk, drawers, open shelving and wardrobe on the rear wall.
    box(e,-0.30,3.50,0.86,1.12,4.12,0.98,oak)
    box(e,0.35,3.54,0.10,1.08,4.08,0.84,cabinet)
    3.times do |i|
      z = 0.18 + i * 0.21
      box(e,0.40,3.47,z,1.02,3.51,z+0.17,cabinet)
      box(e,0.60,3.44,z+0.12,0.83,3.46,z+0.145,accent)
    end
    box(e,0.12,3.82,0.98,1.08,4.18,2.68,oak)
    box(e,1.12,3.94,0.08,2.28,4.25,2.76,cabinet)
    box(e,1.15,3.84,0.08,1.20,3.90,2.74,accent)
    [0.55,0.75,0.95,1.15].each { |z| box(e,1.70,3.82,z,1.82,3.86,z+0.025,accent) }

    # Arched mirror approximation using small faces around a half-circle.
    cx = -0.02
    base = 1.18
    radius = 0.86
    24.times do |i|
      a0 = Math::PI * i / 24.0
      a1 = Math::PI * (i + 1) / 24.0
      outer0 = [cx + radius*Math.cos(a0),4.50,base + radius*Math.sin(a0)]
      outer1 = [cx + radius*Math.cos(a1),4.50,base + radius*Math.sin(a1)]
      inner0 = [cx + (radius-0.065)*Math.cos(a0),4.485,base+(radius-0.065)*Math.sin(a0)]
      inner1 = [cx + (radius-0.065)*Math.cos(a1),4.485,base+(radius-0.065)*Math.sin(a1)]
      face(e,[outer0,outer1,inner1,inner0],cabinet)
      face(e,[inner0,inner1,[inner1[0],4.485,base],[inner0[0],4.485,base]],mirror)
    end
    box(e,-0.88,3.78,1.10,0.85,4.30,1.22,oak)

    # TV and floating media cabinet on the right wall.
    box(e,2.32,0.63,1.12,2.36,2.55,2.23,accent)
    box(e,2.29,0.70,1.18,2.31,2.48,2.16,tv)
    box(e,1.58,-2.30,0.60,2.38,0.35,0.82,oak)
    box(e,1.78,-2.40,0.08,2.40,-0.25,0.59,oak)
    box(e,1.73,-2.32,0.58,2.28,-0.26,0.61,cabinet)

    # Decorative light window frame on the right wall.
    box(e,2.37,2.78,1.39,2.46,3.76,1.46,cabinet)
    box(e,2.37,2.78,2.48,2.46,3.76,2.55,cabinet)
    box(e,2.37,3.69,1.42,2.46,3.76,2.52,cabinet)

    eye = Geom::Point3d.new(0, -6.8, 1.62)
    target = Geom::Point3d.new(0, 1.15, 1.42)
    up = Geom::Vector3d.new(0, 0, 1)
    model.active_view.camera = Sketchup::Camera.new(eye, target, up, true)
    model.active_view.camera.fov = 48
    model.commit_operation
    UI.messagebox("Quarto de teste criado. Salve como .skp ou exporte scene.json com o exporter do projeto.")
  rescue => error
    model.abort_operation if model
    UI.messagebox("Falha ao criar o quarto: #{error.message}")
  end
end

ArchvizBedroomTest.run
