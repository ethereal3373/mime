extends Node
## Lets Claude see this game while Mime runs it hidden and it draws with OpenGL
## (Godot's "Compatibility" renderer). Started in any other way, it does nothing.
##
## To use it: copy this file into the project, and add it in project.godot:
##
##     [autoload]
##     MimePicture="*res://mime_picture.gd"

var _start := ""


func _ready() -> void:
	process_mode = Node.PROCESS_MODE_ALWAYS  # also while the game is paused
	var folder := OS.get_environment("MIME_PICTURES")
	set_process(not folder.is_empty())
	if not folder.is_empty():
		_start = folder.path_join(str(OS.get_process_id()))
		FileAccess.open(_start + ".ready", FileAccess.WRITE)


func _process(_delta: float) -> void:
	if not FileAccess.file_exists(_start + ".want"):
		return
	DirAccess.remove_absolute(_start + ".want")
	await RenderingServer.frame_post_draw
	var image := get_tree().root.get_texture().get_image()
	image.convert(Image.FORMAT_RGBA8)
	var file := FileAccess.open(_start + ".new", FileAccess.WRITE)
	if file == null:
		return  # Mime has closed the folder meanwhile
	file.store_string("MIME %d %d RGBA down\n" % [image.get_width(), image.get_height()])
	file.store_buffer(image.get_data())
	file.close()
	DirAccess.rename_absolute(_start + ".new", _start + ".picture")  # complete, or not there at all
