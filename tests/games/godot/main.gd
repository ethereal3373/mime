extends Node3D
# Extra words after "--": "capture" locks the mouse, "fullscreen" = exclusive fullscreen.
# A cube that turns; D (held) moves it right; a click paints it red.
var cube := MeshInstance3D.new()
var mat := StandardMaterial3D.new()
var clock := 0.0
var last := 0.0
var d_events := 0
var other_keys := 0
var clicks := 0
var held := 0.0
var focus := "never"
var looks := 0
func _ready():
	if "capture" in OS.get_cmdline_user_args(): Input.mouse_mode = Input.MOUSE_MODE_CAPTURED
	if "fullscreen" in OS.get_cmdline_user_args(): DisplayServer.window_set_mode(DisplayServer.WINDOW_MODE_EXCLUSIVE_FULLSCREEN)
	var cam := Camera3D.new(); cam.position = Vector3(0, 0, 5); add_child(cam)
	var sun := DirectionalLight3D.new(); sun.rotation = Vector3(-0.6, 0.5, 0); add_child(sun)
	cube.mesh = BoxMesh.new(); mat.albedo_color = Color.DODGER_BLUE; cube.material_override = mat; add_child(cube)
func _notification(what):
	if what == NOTIFICATION_APPLICATION_FOCUS_IN: focus = "in"
	if what == NOTIFICATION_APPLICATION_FOCUS_OUT: focus = "out"
func _input(event):
	if event is InputEventMouseMotion: looks += 1
	if event is InputEventKey and event.pressed:
		if event.keycode == KEY_D: d_events += 1
		else: other_keys += 1
	if event is InputEventMouseButton and event.pressed:
		clicks += 1; mat.albedo_color = Color.RED
func _process(delta):
	clock += delta; cube.rotation.y += delta
	if Input.is_key_pressed(KEY_D): held += delta; cube.position.x += delta
	if clock - last > 1.0:
		last = clock
		var img := get_viewport().get_texture().get_image()
		var colors := {}
		for x in range(0, img.get_width(), 20):
			for y in range(0, img.get_height(), 20): colors[img.get_pixel(x, y).to_html()] = true
		print("t=%.0f fps=%d focus=%s d=%d other=%d held=%.2f clicks=%d looks=%d mouse_mode=%d x=%.2f own_colors=%d" % [clock, Engine.get_frames_per_second(), focus, d_events, other_keys, held, clicks, looks, Input.mouse_mode, cube.position.x, colors.size()])
