VERSION 5.00
Begin VB.Form Form1
   Caption         =   "Hello"
   ClientHeight    =   3090
End
Attribute VB_Name = "Form1"
Option Explicit
' a comment
Private Declare Function GetTickCount Lib "kernel32" () As Long
Private Sub Command1_Click()
    Dim s As String, n As Long
    s = "say ""hi""" & vbCrLf
    n = &HFF + 1.5E3 + 10&
    If n > 0 And Not IsNull(s) Then MsgBox Left$(s, 3) _
        , vbOKOnly
    d = #1/1/2000#
    Rem old comment
End Sub
Public Property Get Name() As String
End Property
