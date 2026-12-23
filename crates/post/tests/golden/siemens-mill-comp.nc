; CNDT 0.0.0-golden
; POST siemens-mill 0.1.0 UNVERIFIED
; UNVERIFIED POST - PROVE OUT CAREFULLY BEFORE RUNNING
; PREVIEW BUILD - NOT FOR PRODUCTION
; Cutter compensation: the control's D value for each compensated tool must hold wear only, 0 for a new tool
G71 G17 G40 G90 G94
G54
; Contour
; T4 8 mm flat end mill
M5
G53 G0 Z0 D0
T4 M6
M3 S8000
G0 X15 Y30
D1 Z5
G1 Z-4 F150
G41 Y20 F500
X27
G2 X30 Y17 I0 J-3
G1 Y0
X0
Y20
X15
G40 Y30
G0 Z5
M5
M9
M5
G53 G0 Z0 D0
M30
