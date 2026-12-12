"""Spike game (Python, tkinter): a square; Right arrow (held) moves it, a click recolours it.
With --popup it also opens a message box, like a program that reports an error."""
import sys
import time
import tkinter as tk
root = tk.Tk(); root.title("Spike Tk game"); root.geometry("500x300")
canvas = tk.Canvas(root, bg="white"); canvas.pack(fill="both", expand=True); canvas.focus_set()
box = canvas.create_rectangle(50, 100, 110, 160, fill="blue")
state = {"keys": 0, "clicks": 0}
def right(_): state["keys"] += 1; canvas.move(box, 10, 0); show()
def click(_): state["clicks"] += 1; canvas.itemconfig(box, fill="red"); show()
def show(): root.title(f"Spike Tk game keys={state['keys']} clicks={state['clicks']}")
root.bind("<KeyPress-Right>", right); canvas.bind("<Button-1>", click)
if "--popup" in sys.argv:
    from tkinter import messagebox
    root.after(500, lambda: messagebox.showerror("Spike error", "Something went wrong"))
root.mainloop()
